use super::*;

#[test]
fn drags_coalesce_to_the_newest_write_before_any_read() {
    let mut p = Pending::default();
    p.request_read();
    p.set(10, 1);
    p.set(20, 2);
    p.set(30, 3);
    assert_eq!(p.take(), Some(Job::Write(30)));
    assert_eq!(p.take(), Some(Job::Read(3)));
    assert_eq!(p.take(), None);
    p.request_read();
    p.request_read();
    assert_eq!(p.take(), Some(Job::Read(3)));
    assert_eq!(p.take(), None);
}

#[test]
fn a_read_older_than_the_last_drag_is_ignored() {
    let class = std::env::temp_dir().join(format!("spatil-bl-apply-{}", std::process::id()));
    let dev = class.join("acpi_video0");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(dev.join("max_brightness"), "100\n").unwrap();
    std::fs::write(dev.join("brightness"), "40\n").unwrap();
    let mut b = Backlight::probe_in(&class).unwrap();
    b.set_raw(70);
    b.set_raw(80);
    b.apply(Level { raw: 70, generation: 1 });
    assert_eq!(b.current, 80);
    b.apply(Level { raw: 55, generation: 2 });
    assert_eq!(b.current, 55);
    std::fs::remove_dir_all(&class).unwrap();
}

#[test]
fn key_presses_step_from_a_fresh_read_or_onto_a_queued_drag() {
    let mut p = Pending::default();
    p.step(true, 100, 1);
    p.step(true, 100, 2);
    p.step(false, 100, 3);
    p.request_read();
    assert_eq!(p.take(), Some(Job::Step(1, 3)), "net steps, read folded in");
    assert_eq!(p.take(), None);
    p.set(50, 4);
    p.step(true, 100, 5);
    assert_eq!(p.take(), Some(Job::Write(55)));
    assert_eq!(steps_from(40, 100, 2), 50);
    assert_eq!(steps_from(3, 100, -3), 1);
}

#[test]
fn key_steps_are_five_percent_and_clamp() {
    assert_eq!(step(9600, 19200, true), 10560);
    assert_eq!(step(19000, 19200, true), 19200);
    assert_eq!(step(19200, 19200, true), 19200);
    assert_eq!(step(1000, 19200, false), 192, "down stops at 1%");
    assert_eq!(step(500, 1000, false), 450);
    assert_eq!(step(3, 7, false), 2, "a tiny range still moves one unit");
    assert_eq!(step(1, 7, false), 1);
    assert_eq!(step(0, 7, true), 1);
}

fn fake_device(root: &Path, device: &str, name: &str, kind: &str) {
    let dir = root.join("devices").join(device).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
    std::fs::write(dir.join("max_brightness"), "19200\n").unwrap();
    std::fs::write(dir.join("brightness"), "9600\n").unwrap();
    let class = root.join("class/backlight");
    std::fs::create_dir_all(&class).unwrap();
    std::os::unix::fs::symlink(&dir, class.join(name)).unwrap();
}

#[test]
fn the_internal_panel_is_told_apart_on_a_fake_sysfs() {
    let root = std::env::temp_dir().join(format!("spatil-bl-sysfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    fake_device(&root, "pci0000:00/0000:00:02.0/drm/card1/card1-eDP-1", "intel_backlight", "raw");
    fake_device(&root, "pci0000:00/0000:00:01.0/drm/card0/card0-LVDS-1", "radeon_bl0", "raw");
    fake_device(&root, "platform/dsi/drm/card2/card2-DSI-1", "panel_bl", "raw");
    fake_device(&root, "pci0000:00/0000:00:02.0/backlight", "acpi_video0", "firmware");
    fake_device(&root, "pci0000:00/0000:01:00.0/drm/card0/card0-HDMI-A-1", "hdmi_bl", "raw");
    fake_device(&root, "pci0000:00/0000:01:00.0/i2c-5/5-0037", "ddcci5", "raw");
    fake_device(&root, "virtual", "odd_bl", "unknown");
    let class = root.join("class/backlight");
    for (name, internal) in [
        ("intel_backlight", true),
        ("radeon_bl0", true),
        ("panel_bl", true),
        ("acpi_video0", true),
        ("hdmi_bl", false),
        ("ddcci5", false),
        ("odd_bl", false),
    ] {
        assert_eq!(is_internal(&class, name), internal, "{name}");
    }
    let probed = Backlight::probe_in(&class).unwrap();
    assert_eq!((probed.name.as_str(), probed.max, probed.current), ("acpi_video0", 19200, 9600), "internal, then firmware");
    assert_eq!(probed.label(), "Built-in");
    std::fs::remove_dir_all(&root).unwrap();
    fake_device(&root, "pci0000:00/0000:01:00.0/i2c-5/5-0037", "ddcci5", "raw");
    fake_device(&root, "pci0000:00/0000:00:02.0/drm/card1/card1-eDP-1", "intel_backlight", "raw");
    let probed = Backlight::probe_in(&root.join("class/backlight")).unwrap();
    assert_eq!(probed.name, "intel_backlight", "an external DDC/CI monitor that sorts first loses");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn connector_directories_parse() {
    assert_eq!(connector_kind("card1-eDP-1").as_deref(), Some("eDP"));
    assert_eq!(connector_kind("card0-HDMI-A-1").as_deref(), Some("HDMI-A"));
    assert_eq!(connector_kind("backlight"), None);
    assert_eq!(connector_kind("card1"), None);
}

#[test]
fn an_ease_is_one_job_and_ends_where_it_was_asked() {
    let mut pending = Pending::default();
    pending.ease(40, 250, 3);
    assert!(pending.waiting());
    assert_eq!(pending.take(), Some(Job::Ease(40, 250, 3)));
    assert!(!pending.waiting());
    assert_eq!(ease_at(100, 40, 0.0), 100);
    assert_eq!(ease_at(100, 40, 1.0), 40);
    assert!(ease_at(100, 40, 0.5) < 70, "eased out: most of the way by half time");
}

#[test]
fn a_drag_or_key_overrides_a_queued_ease() {
    let mut pending = Pending::default();
    pending.ease(40, 250, 1);
    pending.set(80, 2);
    assert_eq!(pending.take(), Some(Job::Write(80)));
    assert_eq!(pending.take(), None);

    let mut pending = Pending::default();
    pending.ease(40, 250, 1);
    pending.step(true, 100, 2);
    assert_eq!(pending.take(), Some(Job::Write(45)), "the key steps from where the ease was going");
}
