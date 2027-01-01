//! Pictures of the question for a password, with a made-up person, app and number of letters.

use std::path::Path;
use std::time::Duration;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use spatil_config::{OutputEntry, SpatilConfig};
use spatil_hud::render::snapshot::Snapshotter;
use spatil_shell::password::{Asked, PasswordKey};

use super::drawer::{SIZE, backdrop};
use super::snapshot::{FRAME_MS, MOCKUP_TIME, capture_frame, headless, headless_output};
use crate::state::SpatilState;

/// `behind` holds `world.bgra` and `focused.bgra`, each `SIZE`.
pub fn run(out_dir: &Path, behind: &Path) {
    for large in [1.0, 2.0] {
        if let Err(err) = pictures(out_dir, behind, large) {
            eprintln!("hud-snapshot password: {err}");
        }
    }
}

fn asked(people: &[&str]) -> Asked {
    Asked {
        from: Some("kitty".into()),
        wants: "Authentication is needed to run `/usr/bin/pacman -Syu' as the super user".into(),
        people: people.iter().map(|name| name.to_string()).collect(),
        facts: vec![
            ("Action", "org.freedesktop.policykit.exec".into()),
            ("Command", "/usr/bin/pacman -Syu".into()),
            ("Program", "bash, process 48213".into()),
        ],
    }
}

fn pictures(out_dir: &Path, behind: &Path, large: f64) -> Result<(), String> {
    let mut config = SpatilConfig::load();
    config.output = vec![OutputEntry { connector: "nested".into(), scale: large, ..Default::default() }];
    spatil_hud::text::warm_fonts(|| {});
    while !spatil_hud::text::fonts_ready() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let gpu = headless(&config, SIZE.0, SIZE.1)?;
    let shooter = Snapshotter::new(&gpu.device, out_dir, SIZE.0, SIZE.1)?;
    let mut event_loop = EventLoop::<'static, SpatilState>::try_new().map_err(|e| e.to_string())?;
    let display = Display::<SpatilState>::new().map_err(|e| e.to_string())?;
    let mut state = SpatilState::new(display.handle(), event_loop.handle(), event_loop.get_signal(), gpu, config);
    headless_output(&mut state, SIZE);
    std::mem::forget(display);
    state.shell.freeze_orb_clock(MOCKUP_TIME);
    state.rearrange_layers();

    let mut shoot = |name: &str, scene: &str, asked: Asked, others: bool, set: &dyn Fn(&mut SpatilState)| {
        let _ = event_loop.dispatch(Some(Duration::ZERO), &mut state);
        backdrop(&mut state, Some(behind), scene);
        let play = |state: &mut SpatilState, ms: f32| {
            for _ in 0..(ms / FRAME_MS).ceil() as u32 {
                state.last_input = std::time::Instant::now();
                state.shell_facts();
                state.shell.pointer = spatil_shell::geom::Point::new(40.0, 500.0);
                let _ = state.shell.tick_orb(FRAME_MS);
            }
        };
        state.shell.drop_password();
        play(&mut state, 2500.0);
        state.shell.open_password(asked, None);
        state.shell.password_wanted("Password: ");
        set(&mut state);
        play(&mut state, 1000.0);
        state.show_shell();
        // What others get is drawn without what is only for you.
        if others {
            state.wgpu_state.private = None;
        }
        let name = if large > 1.0 { format!("{name}-large") } else { name.to_string() };
        match capture_frame(&shooter, &mut state, &name) {
            Ok(path) => println!("{}", path.display()),
            Err(err) => eprintln!("hud-snapshot {name}: {err}"),
        }
    };

    let sam = || asked(&["Sam"]);
    shoot("typed", "world", sam(), false, &|s| s.shell.password_letters(9));
    shoot("focused", "focused", sam(), false, &|s| s.shell.password_letters(9));
    shoot("others", "world", sam(), true, &|s| s.shell.password_letters(9));
    shoot("empty", "world", sam(), false, &|_| {});
    shoot("full", "world", sam(), false, &|s| s.shell.password_letters(120));
    shoot("checking", "world", sam(), false, &|s| {
        s.shell.password_letters(9);
        s.shell.password_checks();
    });
    shoot("wrong", "world", sam(), false, &|s| {
        s.shell.password_wrong();
        s.shell.password_wanted("Password: ");
    });
    shoot("locked-out", "world", sam(), false, &|s| {
        s.shell.password_said("The account is locked due to 3 failed logins.", false);
        s.shell.password_said("(10 minutes left to unlock)", false);
    });
    shoot("caps", "world", sam(), false, &|s| {
        s.shell.password_letters(4);
        s.shell.password_keyboard(true, Some("us".into()));
    });
    let people = ["Sam", "Amina"];
    shoot("people", "world", asked(&people), false, &|s| s.shell.password_letters(9));
    let facts = |s: &mut SpatilState| {
        s.shell.password_letters(9);
        while s.shell.password_contents()["at"] != "Details" {
            s.shell.password_key(PasswordKey::Next);
        }
        s.shell.password_key(PasswordKey::Space);
    };
    shoot("details", "world", sam(), false, &facts);
    shoot("finger", "world", sam(), false, &|s| {
        s.shell.password_starts(0);
        s.shell.password_said("Place your finger on the fingerprint reader", false);
    });
    shoot("broken", "world", sam(), false, &|s| s.shell.password_broken());
    let unknown = Asked { from: None, wants: "Authentication is required to install software".into(), ..sam() };
    shoot("unknown", "world", unknown, false, &|_| {});
    Ok(())
}
