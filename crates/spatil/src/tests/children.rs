use super::*;

fn spawn(script: &str) -> Child {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(script);
    own_group(&mut cmd).spawn().unwrap()
}

#[test]
fn a_child_that_exits_on_its_own_is_dropped() {
    let mut children = Children::default();
    let mut child = spawn("exit 0");
    children.track(&child, "quick");
    child.wait().unwrap();
    assert!(children.is_empty());
}

#[test]
fn sigterm_ends_a_child_and_what_it_started() {
    let mut children = Children::default();
    let mut child = spawn("sleep 30 & sleep 30; wait");
    children.track(&child, "sleeper");
    assert_eq!(children.len(), 1);
    let started = Instant::now();
    children.terminate(Duration::from_secs(2));
    assert!(started.elapsed() < Duration::from_secs(1), "SIGTERM was enough");
    child.wait().unwrap();
    let group = -(child.id() as i32);
    let gone = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        (unsafe { libc::kill(group, 0) }) == -1
    });
    assert!(gone, "the background sleep went with its group");
}

#[test]
fn a_child_that_ignores_sigterm_is_killed_after_the_grace() {
    let mut children = Children::default();
    let mut child = spawn("trap '' TERM; while :; do sleep 0.05; done");
    std::thread::sleep(Duration::from_millis(100));
    children.track(&child, "stubborn");
    let started = Instant::now();
    children.terminate(Duration::from_millis(300));
    assert!(started.elapsed() >= Duration::from_millis(300));
    let status = child.wait().unwrap();
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}

#[test]
fn one_child_can_be_asked_after_and_ended_with_what_it_started() {
    let mut children = Children::default();
    let mut other = spawn("sleep 30");
    let mut child = spawn("trap '' TERM; sleep 30 & sleep 30; wait");
    let other_id = children.track(&other, "other").unwrap();
    let id = children.track(&child, "stuck").unwrap();
    assert!(children.is_running(id));
    children.kill(id);
    child.wait().unwrap();
    assert!(!children.is_running(id));
    assert!(children.is_running(other_id), "the others are left alone");
    children.kill(other_id);
    other.wait().unwrap();
}
