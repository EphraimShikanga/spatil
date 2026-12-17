use super::*;

#[test]
fn a_command_goes_out_and_its_reply_comes_back() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut client = Client::from_stream(ours);
    client.send(&SpatilCommand::new("scene_state")).unwrap();

    let mut server = BufReader::new(theirs);
    let mut line = String::new();
    server.read_line(&mut line).unwrap();
    let command: SpatilCommand = serde_json::from_str(&line).unwrap();
    assert_eq!(command.command, "scene_state");
    assert!(command.window_id.is_none() && command.args.is_empty());

    let reply = SpatilEvent::with_data("scene_state", serde_json::json!({ "windows": 2 }));
    let mut line = serde_json::to_vec(&reply).unwrap();
    line.push(b'\n');
    server.get_mut().write_all(&line).unwrap();
    drop(server);
    let event = client.next_event().unwrap().unwrap();
    assert_eq!(event.event, "scene_state");
    assert_eq!(event.data.unwrap()["windows"], 2);
    assert!(client.next_event().unwrap().is_none());
}
