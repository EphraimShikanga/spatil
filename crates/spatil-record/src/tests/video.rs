use super::*;

const WANTED: Wanted = Wanted { part: None, fps: 30, quality: 24 };

#[test]
fn a_part_stays_inside_and_even() {
    let part = |x, y, w, h| Some(Rect { x, y, w, h });
    assert_eq!(cut((1919, 1079), None), Rect { x: 0, y: 0, w: 1918, h: 1078 });
    assert_eq!(cut((1920, 1080), part(1900, 1000, 300, 300)), Rect { x: 1900, y: 1000, w: 20, h: 80 });
    assert_eq!(cut((100, 100), part(500, 500, 10, 10)), Rect { x: 98, y: 98, w: 2, h: 2 });
}

#[test]
fn only_what_is_too_large_is_made_smaller() {
    assert_eq!(fitted((1920, 1080), (4096, 4096)), (1920, 1080));
    assert_eq!(fitted((5120, 1440), (4096, 4096)), (4096, 1152));
    assert_eq!(fitted((800, 1200), (800, 600)), (400, 600));
}

#[test]
fn a_window_of_another_size_is_put_in_the_middle() {
    let line = filters(Kind::Processor, (800, 1200), None, (800, 600));
    assert!(line.contains("scale=400:600") && line.ends_with("pad=w=800:h=600:x=200:y=0"), "{line}");
    assert!(!filters(Kind::Graphics, (800, 600), None, (800, 600)).contains("pad"));
}

fn encoded(sizes: &[(u32, u32)]) -> Vec<(i64, bool)> {
    let mut encoder = Encoder::open(Kind::Processor, None, sizes[0], WANTED).unwrap();
    let mut packets = vec![];
    let mut keep = |packet: &mut Packet| {
        packets.push((packet.pts, packet.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0));
        Ok(())
    };
    for (n, size) in sizes.iter().enumerate() {
        let mut pixels = vec![n as u8 * 20; (size.0 * size.1 * 4) as usize];
        let picture = Picture { size: *size, pixels: Pixels::Memory(pixels.as_mut_ptr(), size.0 as usize * 4) };
        encoder.give(&picture, n as i64 * 3000, n % 4 == 0, &mut keep).unwrap();
    }
    encoder.finish(&mut keep).unwrap();
    assert_eq!(encoder.size(), sizes[0]);
    packets
}

#[test]
fn every_picture_comes_out_at_its_time_and_keys_where_asked() {
    let packets = encoded(&[(320, 200); 9]);
    assert_eq!(packets.iter().map(|(at, _)| *at).collect::<Vec<_>>(), (0..9).map(|n| n * 3000).collect::<Vec<_>>());
    assert_eq!(packets.iter().map(|(_, key)| *key).collect::<Vec<_>>(), (0..9).map(|n| n % 4 == 0).collect::<Vec<_>>());
}

#[test]
fn a_new_size_midway_goes_on() {
    assert_eq!(encoded(&[(320, 200), (320, 200), (500, 311), (100, 400)]).len(), 4);
}

#[test]
fn a_chip_that_is_not_there_is_an_error() {
    let mut pixels = [0u8; 64 * 64 * 4];
    let picture = Picture { size: (64, 64), pixels: Pixels::Memory(pixels.as_mut_ptr(), 256) };
    assert!(works(Kind::Graphics, Some(Path::new("/dev/dri/nothing")), &picture, WANTED).is_err());
    assert!(works(Kind::Graphics, None, &picture, WANTED).is_err());
}
