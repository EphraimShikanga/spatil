use super::*;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("spatil-door-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn lock(&self, number: u32) -> PathBuf {
        self.0.join(format!(".X{number}-lock"))
    }

    fn socket(&self, number: u32) -> PathBuf {
        self.0.join(format!(".X11-unix/X{number}"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A process that has ended.
fn gone() -> u32 {
    let mut child = std::process::Command::new("true").spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

#[test]
fn two_doors_never_share_a_number() {
    let folder = Folder::new("two");
    let (first, second) = (Door::open(&folder.0).unwrap(), Door::open(&folder.0).unwrap());
    assert_eq!((first.display(), second.display()), (":0".into(), ":1".into()));
    assert_eq!(holder(&fs::read_to_string(folder.lock(0)).unwrap()), Some(std::process::id() as i32));
}

#[test]
fn a_door_leaves_nothing_behind_and_its_number_is_free_again() {
    let folder = Folder::new("nothing");
    drop(Door::open(&folder.0).unwrap());
    assert!(!folder.lock(0).exists() && !folder.socket(0).exists());
    assert_eq!(Door::open(&folder.0).unwrap().display(), ":0");
}

#[test]
fn what_a_crash_left_is_cleared() {
    let folder = Folder::new("crash");
    fs::create_dir(folder.0.join(".X11-unix")).unwrap();
    fs::set_permissions(folder.0.join(".X11-unix"), fs::Permissions::from_mode(0o1777)).unwrap();
    fs::write(folder.lock(0), format!("{:>10}\n", gone())).unwrap();
    drop(UnixListener::bind(folder.socket(0)).unwrap());
    assert_eq!(Door::open(&folder.0).unwrap().display(), ":0");
}

#[test]
fn a_lock_that_is_held_or_makes_no_sense_is_left_alone() {
    let folder = Folder::new("held");
    fs::write(folder.lock(0), format!("{:>10}\n", std::process::id())).unwrap();
    fs::write(folder.lock(1), "what is this\n").unwrap();
    assert_eq!(Door::open(&folder.0).unwrap().display(), ":2");
    assert!(folder.lock(0).exists() && folder.lock(1).exists());
}

#[test]
fn a_socket_somebody_listens_on_is_left_alone_even_without_a_lock() {
    let folder = Folder::new("listens");
    fs::create_dir(folder.0.join(".X11-unix")).unwrap();
    fs::set_permissions(folder.0.join(".X11-unix"), fs::Permissions::from_mode(0o1777)).unwrap();
    let _other = UnixListener::bind(folder.socket(0)).unwrap();
    assert_eq!(Door::open(&folder.0).unwrap().display(), ":1");
    assert!(folder.socket(0).exists() && !folder.lock(0).exists());
}

#[test]
fn a_folder_without_the_sticky_bit_is_not_used() {
    let folder = Folder::new("sticky");
    fs::create_dir(folder.0.join(".X11-unix")).unwrap();
    fs::set_permissions(folder.0.join(".X11-unix"), fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(Door::open(&folder.0).err().unwrap().kind(), ErrorKind::PermissionDenied);
}

#[test]
fn everyone_who_waits_is_turned_away_and_known() {
    let folder = Folder::new("away");
    let door = Door::open(&folder.0).unwrap();
    assert!(door.turn_away().is_empty());
    let _named = UnixStream::connect(folder.socket(0)).unwrap();
    let unnamed = SocketAddr::from_abstract_name(folder.socket(0).as_os_str().as_encoded_bytes()).unwrap();
    let _unnamed = UnixStream::connect_addr(&unnamed).unwrap();
    assert_eq!(door.turn_away(), [std::process::id(); 2]);
    assert!(door.turn_away().is_empty());
}
