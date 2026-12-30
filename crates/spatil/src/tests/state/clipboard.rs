use std::io::Read;

use super::*;

fn pipe() -> (File, File) {
    let (reader, writer) = std::io::pipe().unwrap();
    (File::from(OwnedFd::from(reader)), File::from(OwnedFd::from(writer)))
}

#[test]
fn a_picture_larger_than_a_pipe_arrives_whole() {
    let (mut reader, writer) = pipe();
    let sent: Vec<u8> = (0..300_000u32).map(|i| i as u8).collect();
    let expected = sent.clone();
    let paste = std::thread::spawn(move || write_all(writer, &sent));
    let mut got = Vec::new();
    reader.read_to_end(&mut got).unwrap();
    assert!(paste.join().unwrap().is_ok());
    assert!(got == expected);
}

#[test]
fn an_app_that_closes_the_pipe_ends_the_paste() {
    let (reader, writer) = pipe();
    drop(reader);
    assert!(write_all(writer, &[0; 10_000]).is_err());
}
