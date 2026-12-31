use super::*;
use serde_json::json;

const IDLE: &str = include_str!("../testdata/pw-dump-idle.json");

fn idle() -> Graph {
    let mut g = Graph::default();
    g.feed(IDLE.as_bytes(), |_| true).expect("fixture parses");
    g
}

fn node(id: u32, class: &str, state: &str, props: Value) -> Value {
    let mut p = props.as_object().cloned().unwrap_or_default();
    p.insert("media.class".into(), json!(class));
    json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"state": state, "props": p, "params": {}}})
}

fn link(id: u32, output: u32, input: u32) -> Value {
    json!({"id": id, "type": "PipeWire:Interface:Link", "info": {"output-node-id": output, "input-node-id": input, "state": "active"}})
}

fn with(values: Vec<Value>) -> Graph {
    let mut g = idle();
    g.apply(&Value::Array(values));
    g
}

#[test]
fn the_captured_dump_yields_the_sinks_named_by_nick_with_mapped_icons() {
    let s = idle().model();
    let sinks: Vec<_> = s.sinks.iter().map(|s| (s.id, s.name.as_str(), s.icon)).collect();
    assert_eq!(
        sinks,
        vec![
            (94, "ThinkPad USB-C Dock Audio", OutputIcon::Speakers),
            (58, "Headphones", OutputIcon::Headphones),
            (88, "LG ULTRAWIDE", OutputIcon::Monitor),
            (74, "HDMI 2", OutputIcon::Monitor),
            (59, "HDMI 3", OutputIcon::Monitor),
        ]
    );
    let master = s.master().expect("default sink");
    assert_eq!(master.id, 88);
    assert!((master.volume - 0.38).abs() < 0.005, "wpctl shows 0.38, got {}", master.volume);
    assert!(!master.muted);
    assert!(s.apps.is_empty() && s.privacy.is_empty() && s.bluez_playing.is_empty());
}

#[test]
fn outputs_sort_by_priority_then_id() {
    let g = with(vec![
        node(600, "Audio/Sink", "idle", json!({"node.nick": "Tie B", "priority.session": 1009})),
        node(590, "Audio/Sink", "idle", json!({"node.nick": "Tie A", "priority.session": 1009})),
        node(610, "Audio/Sink", "idle", json!({"node.nick": "Unranked"})),
    ]);
    let ids: Vec<u32> = g.model().sinks.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![94, 58, 590, 600, 88, 74, 59, 610]);
    assert_eq!(g.model().master().map(|m| m.id), Some(88), "the default is found by name, not position");
}

#[test]
fn the_captured_dump_yields_the_sources_and_the_default_input() {
    let s = idle().model();
    assert_eq!(s.sources.iter().map(|s| s.id).collect::<Vec<_>>(), vec![44, 80, 93]);
    assert_eq!(s.input().map(|i| i.name.as_str()), Some("Digital Microphone"));
}

#[test]
fn volume_is_the_cube_root_of_the_mean_channel_amplitude() {
    assert!((ui_volume(&[0.125, 0.125]) - 0.5).abs() < 1e-6);
    assert!((ui_volume(&[0.0, 0.25]) - 0.5).abs() < 1e-6);
    assert_eq!(ui_volume(&[]), 0.0);
    let params = json!({"Props": [{"device": "hw:0"}, {"channelVolumes": [1.0, 1.0], "mute": true}]});
    assert_eq!(parse_volume(&params), Some((1.0, true)));
}

#[test]
fn concatenated_arrays_stream_and_a_removed_default_falls_back_to_the_configured_one() {
    let text = format!("{IDLE}\n[\n  {{ \"id\": 88, \"info\": null }}\n]\n");
    let mut g = Graph::default();
    let mut seen = 0;
    g.feed(text.as_bytes(), |_| {
        seen += 1;
        true
    })
    .unwrap();
    assert_eq!(seen, 2);
    let s = g.model();
    assert!(s.sinks.iter().all(|s| s.id != 88));
    assert_eq!(s.master().map(|m| m.id), Some(58), "default.configured.audio.sink");
}

#[test]
fn metadata_deltas_change_and_remove_defaults() {
    let mut g = idle();
    g.apply(&json!([{"id": 40, "type": "PipeWire:Interface:Metadata", "metadata": [
        {"subject": 0, "key": "default.audio.sink", "type": "Spa:String:JSON", "value": "{\"name\":\"alsa_output.usb-Lenovo_ThinkPad_USB-C_Dock_Audio_000000000000-00.analog-stereo\"}"}
    ]}]));
    assert_eq!(g.model().master().map(|m| m.id), Some(94), "a JSON string value");
    g.apply(&json!([{"id": 40, "type": "PipeWire:Interface:Metadata", "metadata": [
        {"subject": 0, "key": "default.audio.sink", "type": null, "value": null},
        {"subject": 0, "key": "default.configured.audio.sink", "type": null, "value": null}
    ]}]));
    assert_eq!(g.model().master().map(|m| m.id), Some(94), "no defaults: the highest priority.session");
    g.apply(&json!([{"id": 40, "metadata": null}]));
    assert!(g.model().input().is_some());
}

#[test]
fn a_partial_update_keeps_what_it_does_not_mention() {
    let mut g = idle();
    g.apply(&json!([{"id": 88, "info": {"state": "running", "params": {"Props": []}}}]));
    let s = g.model();
    let m = s.master().unwrap();
    assert_eq!(m.name, "LG ULTRAWIDE");
    assert!((m.volume - 0.38).abs() < 0.005);
    assert!(g.running(88));
}

#[test]
fn playback_streams_group_per_application() {
    let g = with(vec![
        json!({"id": 300, "type": "PipeWire:Interface:Client", "info": {"props": {"application.name": "Music", "application.process.id": 777}}}),
        node(200, "Stream/Output/Audio", "running", json!({"application.name": "Firefox", "application.process.id": 4100, "node.name": "Firefox"})),
        node(201, "Stream/Output/Audio", "idle", json!({"application.name": "Firefox", "application.process.id": "4100"})),
        node(202, "Stream/Output/Audio", "running", json!({"client.id": 300, "node.name": "spotify"})),
        json!({"id": 200, "info": {"params": {"Props": [{"channelVolumes": [0.512, 0.512], "mute": false}]}}}),
    ]);
    let apps = g.model().apps;
    assert_eq!(apps.len(), 2);
    assert_eq!((apps[0].name.as_str(), apps[0].ids.clone(), apps[0].pid), ("Firefox", vec![200, 201], Some(4100)));
    assert!((apps[0].volume - 0.8).abs() < 1e-4);
    assert_eq!((apps[1].name.as_str(), apps[1].pid), ("Music", Some(777)));
}

#[test]
fn the_microphone_rows_are_running_captures_one_per_application() {
    let g = with(vec![
        node(210, "Stream/Input/Audio", "running", json!({"application.name": "Discord", "application.process.id": 4242})),
        node(211, "Stream/Input/Audio", "running", json!({"application.name": "Discord", "application.process.id": 4242})),
        link(500, 80, 210),
        node(212, "Stream/Input/Audio", "running", json!({"application.name": "Volume meter"})),
        link(501, 88, 212),
        node(213, "Stream/Input/Audio", "running", json!({"application.name": "OBS", "stream.monitor": true})),
        node(214, "Stream/Input/Audio", "idle", json!({"application.name": "Zoom"})),
    ]);
    let p = g.model().privacy;
    assert_eq!(p, vec![PrivacyUser { kind: PrivacyKind::Microphone, app: "Discord".into(), pid: Some(4242), node_ids: vec![210, 211], hears: vec![80] }]);
    let mut g = g;
    g.apply(&json!([{"id": 210, "info": {"params": {"Props": [{"channelVolumes": [1.0], "mute": true}]}}}]));
    assert_eq!(g.model().privacy[0].node_ids, vec![211], "Stop mutes a stream, which takes it off the row");
}

#[test]
fn an_app_is_silenced_when_every_microphone_it_listens_to_is_muted() {
    let mute = |id: u32, on: bool| json!({"id": id, "info": {"params": {"Props": [{"channelVolumes": [1.0], "mute": on}]}}});
    let mut g = with(vec![
        node(81, "Audio/Source", "running", json!({"node.name": "usb"})),
        node(210, "Stream/Input/Audio", "running", json!({"application.name": "Discord"})),
        node(211, "Stream/Input/Audio", "running", json!({"application.name": "Discord"})),
        node(212, "Stream/Input/Audio", "running", json!({"application.name": "Zoom"})),
        link(500, 80, 210),
        link(501, 81, 211),
        mute(80, true),
    ]);
    let silenced = |g: &Graph| {
        let state = g.model();
        state.privacy.iter().map(|user| state.silenced(user)).collect::<Vec<_>>()
    };
    assert_eq!(silenced(&g), [false, false], "the second microphone still hears; where Zoom's sound comes from isn't known");
    g.apply(&json!([mute(81, true)]));
    assert_eq!(silenced(&g), [true, false]);
    assert_eq!(g.model().privacy.len(), 2, "it still has the microphone, so it stays on the list");
    g.apply(&json!([mute(80, false)]));
    assert_eq!(silenced(&g), [false, false]);
}

#[test]
fn the_camera_row_is_a_running_consumer_of_a_video_source() {
    let mut g = with(vec![
        json!({"id": 301, "type": "PipeWire:Interface:Client", "info": {"props": {"application.name": "Firefox", "application.process.id": 4100}}}),
        node(220, "Stream/Input/Video", "running", json!({"client.id": 301})),
        link(502, 85, 220),
    ]);
    let p = g.model().privacy;
    assert_eq!(p, vec![PrivacyUser { kind: PrivacyKind::Camera, app: "Firefox".into(), pid: Some(4100), node_ids: vec![220], hears: vec![] }]);
    g.apply(&json!([{"id": 220, "info": {"state": "paused"}}]));
    assert!(g.model().privacy.is_empty());
    g.apply(&json!([{"id": 220, "info": {"state": "running"}}, {"id": 502, "info": null}]));
    assert!(g.model().privacy.is_empty(), "no link, no camera");
}

#[test]
fn a_bluez_sink_with_a_running_stream_is_playing_sound() {
    let mut g = with(vec![
        json!({"id": 400, "type": "PipeWire:Interface:Device", "info": {"props": {"device.api": "bluez5", "api.bluez5.address": "aa:bb:cc:dd:ee:ff", "device.form-factor": "headphone"}}}),
        node(401, "Audio/Sink", "running", json!({"device.id": 400, "device.api": "bluez5", "node.name": "bluez_output.AA_BB", "node.description": "WH-1000XM4"})),
        node(402, "Stream/Output/Audio", "running", json!({"application.name": "Firefox"})),
        link(503, 402, 401),
    ]);
    let s = g.model();
    let bt = s.sinks.iter().find(|s| s.id == 401).unwrap();
    assert_eq!((bt.name.as_str(), bt.icon), ("WH-1000XM4", OutputIcon::Headphones));
    assert_eq!(s.bluez_playing, vec!["AA:BB:CC:DD:EE:FF".to_string()]);
    g.apply(&json!([{"id": 402, "info": {"state": "idle"}}]));
    assert!(g.model().bluez_playing.is_empty());
}

#[test]
fn icons_map_from_form_factor_then_icon_names_then_hdmi_hints() {
    let p = |v: Value| v.as_object().cloned().unwrap();
    assert_eq!(output_icon(&p(json!({"device.form-factor": "headset"})), None), OutputIcon::Headphones);
    assert_eq!(output_icon(&p(json!({"device.form-factor": "tv"})), None), OutputIcon::Monitor);
    assert_eq!(output_icon(&p(json!({})), Some(&p(json!({"device.icon-name": "audio-headphones-bluetooth"})))), OutputIcon::Headphones);
    assert_eq!(output_icon(&p(json!({"device.icon_name": "video-display"})), None), OutputIcon::Monitor);
    assert_eq!(output_icon(&p(json!({"node.name": "alsa_output.pci-0000_01_00.1.hdmi-stereo"})), None), OutputIcon::Monitor);
    assert_eq!(output_icon(&p(json!({"device.icon-name": "audio-card-analog-usb"})), None), OutputIcon::Speakers);
    assert_eq!(OutputIcon::Monitor.design_icon(), "out-monitor");
}

#[test]
fn the_short_name_prefers_the_nick_and_tidies_whitespace() {
    let p = |v: Value| v.as_object().cloned().unwrap();
    assert_eq!(short_name(&p(json!({"node.nick": " Speaker ", "node.description": "500 Series"}))), "Speaker");
    assert_eq!(short_name(&p(json!({"node.nick": "", "node.description": "USB\n  DAC"}))), "USB DAC");
}

#[test]
fn broken_output_stops_the_stream_after_applying_what_came_before() {
    let mut g = Graph::default();
    let text = r#"[{"id": 5, "type": "PipeWire:Interface:Node", "info": {"state": "idle", "props": {"media.class": "Audio/Sink", "node.nick": "A"}}}] [{"id": "#;
    assert!(g.feed(text.as_bytes(), |_| true).is_err());
    assert_eq!(g.model().sinks.len(), 1);
}

#[test]
fn an_empty_graph_has_no_devices() {
    let s = Graph::default().model();
    assert!(s.sinks.is_empty() && s.master().is_none() && s.input().is_none() && !s.in_use());
    assert!(!on_path("spatil-no-such-binary"));
}

#[test]
fn wpctl_arguments_for_every_request() {
    let a = |r| wpctl_args(&r).join(" ");
    assert_eq!(a(Request::SetDefault(58)), "set-default 58");
    assert_eq!(a(Request::SetVolume { target: Target::Node(200), volume: 0.8 }), "set-volume 200 0.800");
    assert_eq!(a(Request::SetVolume { target: Target::DefaultSink, volume: 1.7 }), "set-volume @DEFAULT_AUDIO_SINK@ 1.000");
    assert_eq!(a(Request::StepVolume { target: Target::DefaultSink, up: true, percent: 5.0 }), "set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+");
    assert_eq!(a(Request::StepVolume { target: Target::DefaultSink, up: false, percent: 2.5 }), "set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 2.5%-");
    assert_eq!(a(Request::SetMute { target: Target::DefaultSink, mute: Mute::Toggle }), "set-mute @DEFAULT_AUDIO_SINK@ toggle");
    assert_eq!(a(Request::SetMute { target: Target::DefaultSource, mute: Mute::Toggle }), "set-mute @DEFAULT_AUDIO_SOURCE@ toggle");
    assert_eq!(a(Request::SetMute { target: Target::Node(210), mute: Mute::On }), "set-mute 210 1");
    assert_eq!(a(Request::SetMute { target: Target::Node(210), mute: Mute::Off }), "set-mute 210 0");
}

#[test]
fn a_drag_coalesces_to_the_last_volume_per_target() {
    let v = |id, volume| Request::SetVolume { target: Target::Node(id), volume };
    let mute = Request::SetMute { target: Target::Node(1), mute: Mute::On };
    let out = coalesce(vec![v(1, 0.1), v(1, 0.2), mute.clone(), v(2, 0.3), v(1, 0.4)]);
    assert_eq!(out, vec![mute, v(2, 0.3), v(1, 0.4)]);
}

#[test]
fn direct_v4l2_users_are_found_in_a_fake_proc_tree() {
    let root = std::env::temp_dir().join(format!("spatil-fake-proc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let proc_entry = |pid: &str, comm: &str, fds: &[&str]| {
        let dir = root.join(pid);
        std::fs::create_dir_all(dir.join("fd")).unwrap();
        std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
        for (i, target) in fds.iter().enumerate() {
            std::os::unix::fs::symlink(target, dir.join("fd").join(i.to_string())).unwrap();
        }
    };
    proc_entry("123", "cheese", &["/dev/null", "/dev/video0"]);
    proc_entry("200", "pipewire", &["/dev/video0"]);
    proc_entry("321", "bash", &["/dev/pts/0"]);
    proc_entry("77", "obs", &["/dev/video12"]);
    std::fs::create_dir_all(root.join("self")).unwrap();
    std::fs::create_dir_all(root.join("999")).unwrap();
    let users = scan_v4l2_users(&root, &V4L2_SKIP);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(users, vec![V4l2User { pid: 77, name: "obs".into() }, V4l2User { pid: 123, name: "cheese".into() }]);
    assert!(scan_v4l2_users(Path::new("/nonexistent-proc"), &V4L2_SKIP).is_empty());
}

#[test]
fn direct_camera_users_merge_without_duplicating_a_pid() {
    let mic = PrivacyUser { kind: PrivacyKind::Microphone, app: "Discord".into(), pid: Some(4242), node_ids: vec![210], hears: vec![] };
    let cam = PrivacyUser { kind: PrivacyKind::Camera, app: "Firefox".into(), pid: Some(4100), node_ids: vec![220], hears: vec![] };
    let direct = [V4l2User { pid: 4100, name: "firefox".into() }, V4l2User { pid: 4242, name: "discord".into() }];
    let merged = merge_direct_camera(&[mic.clone(), cam.clone()], &direct);
    let discord = PrivacyUser { kind: PrivacyKind::Camera, app: "Discord".into(), pid: Some(4242), node_ids: vec![], hears: vec![] };
    assert_eq!(merged, vec![mic, cam, discord]);
    assert_eq!(PrivacyKind::Camera.does(), "sees you");
    assert_eq!((PrivacyKind::Microphone.icon(), PrivacyKind::Camera.icon()), ("privacy-mic", "privacy-camera"));
    let svg = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icons/familiar/privacy-camera.svg"));
    assert!(svg.contains(r#"viewBox="0 0 24 24""#) && svg.contains("#F2F4F8"));
}

#[test]
fn a_shared_screen_is_a_cast_with_its_viewer_and_no_camera() {
    let source = |id: u32, serial: u32, props: Value| {
        let mut all = json!({"object.serial": serial, "application.process.id": 900});
        all.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
        node(id, "Video/Source", "running", all)
    };
    let viewer = |id: u32, name: &str| node(id, "Stream/Input/Video", "running", json!({"application.name": name, "application.process.id": id}));
    let g = with(vec![
        source(701, 52, json!({})),
        source(700, 51, json!({})),
        source(702, 53, json!({"device.api": "v4l2"})),
        viewer(710, "Call"),
        viewer(711, "Mirror"),
        link(720, 700, 710),
        link(721, 702, 711),
    ]);
    let s = g.model();
    let casts: Vec<_> = s.casts.iter().map(|c| (c.serial, c.pid, c.viewers.clone())).collect();
    assert_eq!(casts, vec![(51, Some(900), vec![("Call".to_string(), Some(710))]), (52, Some(900), vec![])], "the oldest first");
    let cameras: Vec<_> = s.privacy.iter().map(|u| (u.kind, u.app.as_str())).collect();
    assert_eq!(cameras, vec![(PrivacyKind::Camera, "Mirror")]);
}
