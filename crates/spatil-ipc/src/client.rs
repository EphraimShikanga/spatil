use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::{SpatilCommand, SpatilEvent, socket_path};

pub struct Client {
    stream: BufReader<UnixStream>,
}

impl Client {
    /// Connects to the compositor whose `general.socket_name` is `socket_name`.
    pub fn connect(socket_name: &str) -> io::Result<Self> {
        Ok(Self::from_stream(UnixStream::connect(socket_path(socket_name))?))
    }

    pub fn from_stream(stream: UnixStream) -> Self {
        Self { stream: BufReader::new(stream) }
    }

    /// Bounds every later read; `None` waits forever.
    pub fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.stream.get_ref().set_read_timeout(timeout)
    }

    pub fn send(&mut self, command: &SpatilCommand) -> io::Result<()> {
        let mut line = serde_json::to_vec(command)?;
        line.push(b'\n');
        self.stream.get_mut().write_all(&line)
    }

    /// The next event, or `None` once the compositor has closed the socket.
    pub fn next_event(&mut self) -> io::Result<Option<SpatilEvent>> {
        let mut line = String::new();
        match self.stream.read_line(&mut line)? {
            0 => Ok(None),
            _ => Ok(Some(serde_json::from_str(&line)?)),
        }
    }
}

#[cfg(test)]
mod tests {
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
}
