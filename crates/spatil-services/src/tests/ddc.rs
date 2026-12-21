use super::*;

fn monitors() -> DdcMonitors {
    DdcMonitors { shared: Arc::new(Shared::default()), monitors: HashMap::new() }
}

fn jobs(m: &DdcMonitors) -> std::sync::MutexGuard<'_, Jobs> {
    m.shared.jobs.lock().unwrap()
}

#[test]
fn a_drag_coalesces_to_its_newest_value_and_waits_out_the_gap() {
    let mut m = monitors();
    m.sync(&[("DP-1".into(), "DP-1".into())]);
    let now = Instant::now();
    assert_eq!(jobs(&m).next(now), Work::Probe("DP-1".into(), "DP-1".into()));
    m.apply(DdcEvent::Probed { name: "DP-1".into(), level: Some((40, 100)) });
    for v in [0.5, 0.6, 0.7] {
        m.set("DP-1", v);
    }
    assert_eq!(m.level("DP-1"), Some(0.7));
    assert_eq!(jobs(&m).next(now), Work::Job("DP-1".into(), Job::Write(70)));
    jobs(&m).written("DP-1", now);
    m.set("DP-1", 0.8);
    m.set("DP-1", 0.9);
    assert_eq!(jobs(&m).next(now + Duration::from_millis(10)), Work::Until(now + WRITE_GAP));
    assert_eq!(jobs(&m).next(now + WRITE_GAP), Work::Job("DP-1".into(), Job::Write(90)));
    assert_eq!(jobs(&m).next(now + WRITE_GAP), Work::Idle);
}

#[test]
fn a_busy_monitor_does_not_starve_another() {
    let mut m = monitors();
    m.sync(&[("DP-1".into(), "DP-1".into()), ("DP-2".into(), "DP-2".into())]);
    let now = Instant::now();
    while matches!(jobs(&m).next(now), Work::Probe(..)) {}
    for name in ["DP-1", "DP-2"] {
        m.apply(DdcEvent::Probed { name: name.into(), level: Some((10, 100)) });
    }
    m.set("DP-1", 0.2);
    m.set("DP-2", 0.3);
    let first = jobs(&m).next(now);
    m.set("DP-1", 0.4);
    let second = jobs(&m).next(now);
    let names: Vec<String> = [first, second]
        .into_iter()
        .map(|w| match w {
            Work::Job(n, _) => n,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["DP-1", "DP-2"]);
}

#[test]
fn a_silent_monitor_takes_no_change_and_an_old_read_is_ignored() {
    let mut m = monitors();
    m.sync(&[("HDMI-A-1".into(), "HDMI-A-1".into()), ("DP-1".into(), "DP-1".into())]);
    assert_eq!(m.monitor("DP-1").unwrap().probe, Probe::Waiting);
    assert!(m.apply(DdcEvent::Probed { name: "HDMI-A-1".into(), level: None }));
    assert!(!m.set("HDMI-A-1", 0.5));
    assert!(!m.step("HDMI-A-1", true));
    assert!(!m.set("DP-1", 0.5), "still probing");
    m.apply(DdcEvent::Probed { name: "DP-1".into(), level: Some((30, 100)) });
    assert!(m.step("DP-1", true));
    assert!(m.step("DP-1", true));
    assert_eq!(m.level("DP-1"), Some(0.4));
    m.apply(DdcEvent::Level { name: "DP-1".into(), raw: 35, generation: 1 });
    assert_eq!(m.level("DP-1"), Some(0.4));
    m.apply(DdcEvent::Level { name: "DP-1".into(), raw: 45, generation: 2 });
    assert_eq!(m.level("DP-1"), Some(0.45));
}

#[test]
fn an_unplugged_monitor_is_forgotten_and_a_moved_one_probed_again() {
    let mut m = monitors();
    m.sync(&[("nested".into(), "DP-1".into())]);
    m.sync(&[("nested".into(), "DP-1".into())]);
    assert_eq!(jobs(&m).probes.len(), 1);
    m.sync(&[("nested".into(), "DP-2".into())]);
    assert_eq!(m.monitor("nested").unwrap().connector, "DP-2");
    {
        let j = jobs(&m);
        assert_eq!(j.forget, ["nested"]);
        assert_eq!(j.probes.last().unwrap().1, "DP-2");
        assert_eq!(j.pending.len(), 1);
    }
    m.sync(&[]);
    assert!(m.monitors.is_empty());
    assert!(jobs(&m).pending.is_empty());
}

fn edid(serial: u8) -> Vec<u8> {
    let mut e = vec![0, 255, 255, 255, 255, 255, 255, 0, 0x22, 0xf0, 0x4b, 0x34, 1, 1, 1, serial, 9, 0x20];
    e.resize(128, 0);
    e
}

#[test]
fn a_connector_with_a_ddc_link_uses_its_own_bus() {
    let root = std::env::temp_dir().join(format!("spatil-ddc-own-{}", std::process::id()));
    let (drm, i2c) = (root.join("drm"), root.join("i2c"));
    std::fs::create_dir_all(drm.join("card1-DP-1")).unwrap();
    std::fs::create_dir_all(i2c.join("i2c-12")).unwrap();
    std::os::unix::fs::symlink(i2c.join("i2c-12"), drm.join("card1-DP-1/ddc")).unwrap();
    assert_eq!(buses_for(&drm, &i2c, "DP-1"), Some(Buses::Own("/dev/i2c-12".into())));
    assert_eq!(buses_for(&drm, &i2c, "DP-11"), None);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_mst_connector_matches_by_edid_among_its_gpus_adapters() {
    let root = std::env::temp_dir().join(format!("spatil-ddc-mst-{}", std::process::id()));
    let (drm, i2c, gpu, other) = (root.join("drm"), root.join("i2c"), root.join("pci/gpu"), root.join("pci/smbus"));
    for d in [drm.join("card1-DP-7"), gpu.join("i2c-20"), gpu.join("i2c-21"), other.join("i2c-16"), i2c.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::os::unix::fs::symlink(&gpu, drm.join("card1")).unwrap();
    std::os::unix::fs::symlink(&gpu, gpu.join("device")).unwrap();
    for (bus, at) in [("i2c-20", &gpu), ("i2c-21", &gpu), ("i2c-16", &other)] {
        std::os::unix::fs::symlink(at.join(bus), i2c.join(bus)).unwrap();
    }
    std::fs::write(drm.join("card1-DP-7/edid"), edid(7)).unwrap();
    let found = buses_for(&drm, &i2c, "DP-7");
    assert_eq!(found, Some(Buses::Match { candidates: vec!["/dev/i2c-20".into(), "/dev/i2c-21".into()], edid: edid(7) }));
    std::fs::write(drm.join("card1-DP-7/edid"), b"").unwrap();
    assert_eq!(buses_for(&drm, &i2c, "DP-7"), None, "nothing plugged in");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn two_monitors_of_one_model_differ_by_serial() {
    assert!(same_monitor(&edid(7), &edid(7)));
    assert!(!same_monitor(&edid(7), &edid(8)));
    assert!(!same_monitor(&[0; 128], &[0; 128]), "no EDID header");
}
