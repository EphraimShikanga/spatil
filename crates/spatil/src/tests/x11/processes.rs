use super::*;

fn app(name: &str, process: u32) -> X11App {
    X11App { name: name.into(), process }
}

#[test]
fn an_app_is_called_by_its_class_not_its_instance() {
    assert_eq!(class_name(b"xterm\0XTerm\0").as_deref(), Some("XTerm"));
    assert_eq!(class_name(b"xterm\0\0"), None);
    assert_eq!(class_name(b"only"), None);
    assert_eq!(class_name(b""), None);
}

#[test]
fn two_processes_of_one_name_are_nobody() {
    let apps = [app("XTerm", 10), app("XTerm", 20), app("XEyes", 30)];
    assert_eq!(process_called(&apps, "XEyes", |_| true), Some(30));
    assert_eq!(process_called(&apps, "XTerm", |_| true), None);
    assert_eq!(process_called(&apps, "XTerm", |pid| pid != 10), Some(20));
    assert_eq!(process_called(&apps, "Gimp", |_| true), None);
}
