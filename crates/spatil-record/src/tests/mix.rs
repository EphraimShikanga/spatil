use super::*;

/// A clock that is `ppm` too fast hears a click at every whole second for `seconds`; how far each
/// lands from its second in the mix, in samples.
fn clicks(ppm: f64, seconds: i64, jitter: bool) -> Vec<i64> {
    let mut mixer = Mixer::new(1).unwrap();
    let speed = 1.0 + ppm / 1e6;
    let (mut heard, mut count) = (vec![], 0i64);
    let mut note = |at: i64, block: &[Sample; BLOCK]| {
        heard.extend(block.iter().enumerate().filter(|(_, s)| s[0] > 0.5).map(|(i, _)| at + i as i64));
        Ok(())
    };
    // In samples of the right clock.
    let when = |sample: i64| sample as f64 / speed;
    while when(count) < (seconds * RATE) as f64 {
        let samples: Vec<Sample> = (count..count + 1000)
            .map(|n| if (when(n) / RATE as f64).round() * RATE as f64 - when(n) < 1.5 && when(n) % (RATE as f64) < 2.0 { [0.9; 2] } else { [0.0; 2] })
            .collect();
        let shaken = if jitter { (count / 1000 * 7919) % 97 - 48 } else { 0 };
        let at = when(count) as i64 + shaken;
        mixer.push(0, at, &samples).unwrap();
        mixer.take(at + 1000, &mut note).unwrap();
        count += 1000;
    }
    heard.dedup_by_key(|at| (*at + RATE / 2) / RATE);
    heard.iter().map(|at| at - (at + RATE / 2) / RATE * RATE).collect()
}

#[test]
fn a_wrong_clock_stays_with_the_pictures() {
    for ppm in [300.0, -300.0] {
        let off = clicks(ppm, 120, true);
        assert!(off.len() >= 118, "{} clicks", off.len());
        // Left alone it would be 1728 samples off by the end.
        assert!(off.iter().all(|off| off.abs() < 240), "{ppm} ppm: {:?}", off.iter().max_by_key(|off| off.abs()));
    }
}

#[test]
fn a_right_clock_is_left_alone() {
    assert!(clicks(0.0, 20, false).iter().all(|off| off.abs() <= 2));
}

fn take_all(mixer: &mut Mixer, end: i64) -> Vec<Sample> {
    let mut all = vec![];
    let mut keep = |at: i64, block: &[Sample; BLOCK]| {
        assert_eq!(at, all.len() as i64);
        all.extend_from_slice(block);
        Ok(())
    };
    mixer.finish(end, &mut keep).unwrap();
    all
}

#[test]
fn a_silent_sound_does_not_hold_up_the_other() {
    let mut mixer = Mixer::new(2).unwrap();
    let mut blocks = 0;
    for second in 0..10 {
        mixer.push(0, second * RATE, &vec![[0.25; 2]; RATE as usize]).unwrap();
        mixer.take((second + 1) * RATE, &mut |_, _| { blocks += 1; Ok(()) }).unwrap();
    }
    assert_eq!(blocks, (10 * RATE - LATE) / BLOCK as i64);
}

#[test]
fn a_sound_that_comes_back_is_put_in_its_place() {
    let mut mixer = Mixer::new(1).unwrap();
    let mut all: Vec<Sample> = vec![];
    let mut keep = |_: i64, block: &[Sample; BLOCK]| { all.extend_from_slice(block); Ok(()) };
    mixer.push(0, 0, &[[0.5; 2]; 4800]).unwrap();
    // Ten minutes without a word costs no memory, and nothing already mixed is mixed again.
    mixer.take(600 * RATE, &mut keep).unwrap();
    mixer.push(0, 600 * RATE - LATE - 4800, &vec![[0.5; 2]; 9600 + LATE as usize]).unwrap();
    mixer.take(600 * RATE + 4800, &mut keep).unwrap();
    assert!(mixer.tracks[0].waiting.len() < 2 * RATE as usize);
    let back = all.iter().skip(RATE as usize).position(|s| s[0] > 0.4).unwrap() as i64 + RATE;
    let mixed = (600 * RATE - LATE) / BLOCK as i64 * BLOCK as i64;
    assert!((back - mixed).abs() < 64, "{back} {mixed}");
}

#[test]
fn what_came_before_the_first_picture_is_left_out() {
    let mut mixer = Mixer::new(1).unwrap();
    let mut samples = vec![[0.5; 2]; 4800];
    samples.extend(vec![[0.1; 2]; 4800]);
    mixer.push(0, -4800, &samples).unwrap();
    let all = take_all(&mut mixer, 4000);
    assert!(all[64..3000].iter().all(|s| (s[0] - 0.1).abs() < 0.01), "{:?}", &all[..80]);
}

#[test]
fn two_loud_sounds_do_not_break() {
    let mut mixer = Mixer::new(2).unwrap();
    for sound in 0..2 {
        mixer.push(sound, 0, &[[0.9; 2]; 4800]).unwrap();
    }
    let all = take_all(&mut mixer, 4000);
    assert!(all[100..3000].iter().all(|s| s[0] > 0.9 && s[0] <= 1.0));
    assert_eq!(softened(0.5), 0.5);
}
