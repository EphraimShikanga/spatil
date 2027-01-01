use super::*;

#[test]
fn the_ring_keeps_the_newest_lines() {
    let mut ring = Ring::new(3);
    for i in 0..5 {
        ring.push(&format!("line {i}"));
    }
    assert_eq!(ring.text(), "line 2\nline 3\nline 4\n");
}

#[test]
fn an_empty_ring_is_empty_text() {
    assert_eq!(Ring::new(3).text(), "");
}

#[test]
fn no_log_holds_a_key_however_fine_it_is() {
    use std::sync::Arc;
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);
    impl Write for Kept {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let kept = Kept::default();
    let out = kept.clone();
    let log = tracing_subscriber::registry()
        .with(filter_fn(names_no_keys))
        .with(EnvFilter::new("trace"))
        .with(fmt::layer().with_ansi(false).with_writer(move || out.clone()));
    tracing::subscriber::with_default(log, || {
        tracing::trace!(target: "smithay::input::keyboard", sym = "hunter", "Calling input filter");
        tracing::info!(target: "smithay::input::keyboard", "Loaded Keymap");
        tracing::trace!(target: "spatil::state", "something else");
    });
    let text = String::from_utf8(kept.0.lock().unwrap().clone()).unwrap();
    assert!(!text.contains("hunter") && text.contains("Loaded Keymap") && text.contains("something else"), "{text}");
}
