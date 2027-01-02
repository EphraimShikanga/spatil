//! Every command the socket takes and every event it sends, as scripts and the website see them.

/// One command: which of `SpatilCommand`'s fields it reads, and the event it answers with.
#[derive(Debug, Clone, Copy)]
pub struct CommandDoc {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub group: &'static str,
    pub summary: &'static str,
    /// What `window_id` is, or "" if unused.
    pub window: &'static str,
    /// What the numbers in `args` are, or "".
    pub args: &'static str,
    /// What `text` holds, or "".
    pub text: &'static str,
    /// What each of `lines` is, or "".
    pub lines: &'static str,
    /// The event it answers with, if any.
    pub reply: Option<&'static str>,
    /// A `spatil msg` line that runs it.
    pub example: &'static str,
}

/// An event Spatil sends on its own, without being asked.
#[derive(Debug, Clone, Copy)]
pub struct EventDoc {
    pub name: &'static str,
    pub summary: &'static str,
    /// What it carries: `window_id`, or the fields of `data`.
    pub carries: &'static str,
}

pub const GROUPS: &[&str] = &[
    "Windows", "Movement", "State", "The orb", "Agent", "Capture", "Input",
];

const fn cmd(
    name: &'static str,
    group: &'static str,
    summary: &'static str,
    example: &'static str,
) -> CommandDoc {
    CommandDoc {
        name,
        aliases: &[],
        group,
        summary,
        window: "",
        args: "",
        text: "",
        lines: "",
        reply: None,
        example,
    }
}

const fn state(name: &'static str, summary: &'static str) -> CommandDoc {
    CommandDoc {
        reply: Some(name),
        ..cmd(name, "State", summary, name)
    }
}

pub const COMMANDS: &[CommandDoc] = &[
    CommandDoc {
        aliases: &["move"],
        window: "the window to place",
        args: "x, y, z: where it stands in the world",
        ..cmd(
            "move_cluster",
            "Windows",
            "Gives a window the free place nearest a point, or stands it there on its own if no workspace is near, and shows it. A window held back for scripts appears there, already in place.",
            "move 3 0 1.5 -2",
        )
    },
    CommandDoc {
        window: "the window to place",
        args: "workspace, and optionally building, floor and place in it: workspaces and buildings count from 1, floors and places from 0",
        ..cmd(
            "place",
            "Windows",
            "Puts a window at an address, as `scene_state` gives them, and shows it. A window already there takes its old place. With only a workspace, it gets the next free place there; a workspace that doesn't exist yet starts near you.",
            "place 3 1 2 0 1",
        )
    },
    CommandDoc {
        window: "the window to take out of its workspace",
        args: "x, z: where in the world; without them, near where it is now",
        ..cmd(
            "place_alone",
            "Windows",
            "Stands a window on its own, outside any workspace, on the nearest clear ground.",
            "place_alone 3 12 -4",
        )
    },
    CommandDoc {
        args: "stays, other: the workspaces' numbers",
        ..cmd(
            "join_workspaces",
            "Windows",
            "Makes the second workspace part of the first, which keeps its number and its place. Its name becomes both, as in Work_Music.",
            "join_workspaces 1 2",
        )
    },
    CommandDoc {
        args: "number, x, z: which workspace, and where in the world its middle goes",
        ..cmd(
            "move_workspace",
            "Windows",
            "Moves a whole workspace there, or to the nearest clear ground. Every window keeps its place in it.",
            "move_workspace 2 20 0",
        )
    },
    CommandDoc {
        args: "number: the workspace's",
        ..cmd(
            "delete_workspace",
            "Windows",
            "Asks every app in a workspace to close, and removes it with the last of them. It does this at once: only Delete in the workspace's menu asks you first.",
            "delete_workspace 2",
        )
    },
    CommandDoc {
        args: "number: the workspace's, from 1",
        text: "its new name; without one it is called by its number again",
        ..cmd("rename_workspace", "Windows", "Names a workspace. One with a name stays when its last window closes.", "rename_workspace Work 2")
    },
    CommandDoc {
        aliases: &["map"],
        window: "the window to show",
        ..cmd(
            "show",
            "Windows",
            "Shows a window that is still held back, where it already stands.",
            "show 3",
        )
    },
    CommandDoc {
        window: "the window to close",
        ..cmd(
            "close",
            "Windows",
            "Asks a window to close, as its own close button would.",
            "close 3",
        )
    },
    CommandDoc {
        aliases: &["camera"],
        args: "x, y, z: the point to look at",
        ..cmd(
            "look_at",
            "Movement",
            "Turns you to face a point in the world, without moving you. With [outputs] model = \"independent\", on the screen under the pointer.",
            "look_at 0 1 -4",
        )
    },
    CommandDoc {
        window: "the window to go to",
        ..cmd(
            "land",
            "Movement",
            "Takes you to a window and focuses it: it comes to the screen under the pointer, with its group if it has one.",
            "land 3",
        )
    },
    CommandDoc {
        args: "number: the workspace's, from 1",
        ..cmd("workspace", "Movement", "Takes you to a workspace, in front of the window you last used there.", "workspace 2")
    },
    CommandDoc {
        args: "yaw, pitch: degrees to the right and up",
        ..cmd("look", "Movement", "Turns your view, as moving the mouse does while you hold the world modifier.", "look 30 -10")
    },
    CommandDoc {
        args: "forward, right: world units",
        ..cmd("walk", "Movement", "Walks you forward and to the right; negative goes back and left.", "walk 1.5 0")
    },
    cmd(
        "reset_view",
        "Movement",
        "Looks straight ahead, level, at eye height. With [outputs] model = \"independent\", a screen other than the main one goes back to its slice of the main one's view.",
        "reset_view",
    ),
    state(
        "scene_state",
        "Every window, with its id, address, position, size, state and the outputs that show it; every workspace; where you are; and what is under the pointer.",
    ),
    state(
        "output_state",
        "Each display: its name, mode, scale and place.",
    ),
    state(
        "outputs",
        "Every output: its name, make, model and serial, place and size in the layout, mode and modes, transform, scale, power, brightness and what controls it (backlight, ddc, probing or none), which one is primary, which one the orb is on, how many layer surfaces it drew last frame, and where you see it from (eye and target). Disabled outputs come last, with enabled false.",
    ),
    CommandDoc {
        text: "the output's name, a key (mode, position, scale, transform, enabled or brightness) and its value",
        args: "the numbers of the value: x and y for position, the scale, 90, 180 or 270 for transform, or 0 to 100 for brightness",
        reply: Some("output"),
        ..cmd(
            "output",
            "State",
            "Changes one output as display tools do, until the config is saved: a mode (\"auto\", \"1920x1080\" or \"1920x1080@60\"), a position, a scale, a transform, enabled true or false, or a brightness from 0 to 100 (the backlight for a laptop panel, DDC/CI for a monitor). Answers whether it applied, why not, and the outputs.",
            "output DP-1 position 1920 0",
        )
    },
    state(
        "frame_stats",
        "How long recent frames took to draw and present.",
    ),
    cmd(
        "frame_stats_reset",
        "State",
        "Starts the frame timings afresh.",
        "frame_stats_reset",
    ),
    state(
        "text_state",
        "The text input and input method in use, if any.",
    ),
    state(
        "keyboard_state",
        "The keyboard layouts and which one is active.",
    ),
    state(
        "touch_state",
        "The touch points down right now, and any gesture they make.",
    ),
    state("input_devices", "The input devices Spatil has open."),
    state(
        "session_state",
        "Idle, lock and keep-awake, the lid, and whether another screen is on (docked), as the session sees them.",
    ),
    state(
        "idle_status",
        "How long you've been idle, the stage reached, what holds it off, and the next stage and when.",
    ),
    state(
        "child_env",
        "The environment every program Spatil starts gets: the variables it sets and the ones it removes.",
    ),
    state(
        "x11_state",
        "Whether X11 apps can open, the display number they are told, and which of their windows are open.",
    ),
    state(
        "session_lock_state",
        "Whether the session is locked, and by what.",
    ),
    state(
        "night_light_state",
        "Whether night light is on, and its warmth now.",
    ),
    state(
        "orb_state",
        "The orb: its corner, whether the control centre is open, and what it shows.",
    ),
    state(
        "magnifier_state",
        "The screens whose picture is enlarged: how far, which part you see in parts of the screen, what it follows, and its label.",
    ),
    state(
        "tray_state",
        "The apps in the tray, in the order the orb shows them.",
    ),
    state(
        "menu_state",
        "The tray menu that is open, if any, with its items.",
    ),
    state(
        "level_state",
        "What the volume display is showing.",
    ),
    CommandDoc {
        window: "the tray item's place in `tray_state`, from 0",
        ..cmd(
            "tray_activate",
            "The orb",
            "Activates a tray item, as a click on its icon would.",
            "tray_activate -w 0",
        )
    },
    cmd(
        "menu_close",
        "The orb",
        "Closes an open tray menu.",
        "menu_close",
    ),
    CommandDoc {
        args: "the value from 0 to 1, then 1 if muted",
        text: "volume, brightness, mic or layout",
        ..cmd(
            "level",
            "The orb",
            "Shows the volume display for a change, as a media key would.",
            "level volume 0.4 0",
        )
    },
    CommandDoc {
        args: "1 for on, 0 for off",
        ..cmd(
            "night_light",
            "The orb",
            "Turns night light on or off.",
            "night_light 1",
        )
    },
    CommandDoc {
        args: "1 for on, 0 for off",
        ..cmd(
            "keep_awake",
            "The orb",
            "Turns Keep awake on or off, as the control centre's toggle does.",
            "keep_awake 1",
        )
    },
    CommandDoc {
        text: "invoke <id> <key>, or clear",
        ..cmd(
            "notification",
            "The orb",
            "Runs a notification's action, or clears them all.",
            "notification clear",
        )
    },
    CommandDoc {
        text: "lock, sleep, logout, restart or shutdown",
        ..cmd(
            "session",
            "The orb",
            "Does what the control centre's session buttons do.",
            "session lock",
        )
    },
    CommandDoc {
        args: "1 for on, 0 for off",
        ..cmd(
            "privacy",
            "The orb",
            "Shows or hides the privacy light.",
            "privacy 1",
        )
    },
    CommandDoc {
        args: "1 for on, 0 for off",
        ..cmd(
            "focus_mode",
            "The orb",
            "Turns Focus on or off.",
            "focus_mode 1",
        )
    },
    CommandDoc {
        args: "how many",
        ..cmd(
            "alerts",
            "The orb",
            "Sets the alert count the orb shows.",
            "alerts 2",
        )
    },
    cmd(
        "demo_alert",
        "The orb",
        "Plays a sample alert on the orb.",
        "demo_alert",
    ),
    CommandDoc {
        text: "idle, listening, thinking, waiting, working, answering or done",
        args: "for working: the step it is on, then how many there are",
        ..cmd(
            "agent_phase",
            "Agent",
            "Puts the orb in one of the agent's phases, for an agent of your own.",
            "agent_phase working 2 4",
        )
    },
    CommandDoc {
        args: "your voice's level, then the answer's, each from 0 to 1",
        ..cmd(
            "agent_level",
            "Agent",
            "Moves the orb's voice ripples.",
            "agent_level 0.6 0",
        )
    },
    CommandDoc {
        text: "what you said",
        ..cmd(
            "agent_transcript",
            "Agent",
            "Shows what the agent heard.",
            "agent_transcript \"tidy my desk\"",
        )
    },
    CommandDoc {
        text: "the answer",
        ..cmd(
            "agent_answer",
            "Agent",
            "Shows the agent's answer.",
            "agent_answer \"Done: four windows moved.\"",
        )
    },
    CommandDoc {
        lines: "one step of the plan",
        ..cmd(
            "agent_plan",
            "Agent",
            "Shows the steps the agent means to take.",
            "agent_plan --line \"Group the terminals\" --line \"Look at the editor\"",
        )
    },
    CommandDoc {
        text: "optional, in any order: an output's name (else the primary), and a deadline in Unix milliseconds after which the request is dropped",
        reply: Some("screenshot"),
        ..cmd(
            "screenshot",
            "Capture",
            "Saves a PNG of one screen, with the cursor.",
            "screenshot DP-1",
        )
    },
    CommandDoc {
        lines: "optional: what may be chosen, each `Monitor: NAME …` or `Window: TITLE (IDENTIFIER)`. Without any: every screen and window",
        reply: Some("share_picked"),
        ..cmd(
            "pick_share",
            "Capture",
            "Asks you what an app may see. The answer has the chosen `line`, or null if you said no. The question closes when the socket does.",
            "pick_share",
        )
    },
    cmd(
        "stop_sharing",
        "Capture",
        "Stops everyone who sees your screen or a window now.",
        "stop_sharing",
    ),
    CommandDoc {
        text: "optional: a deadline, in Unix milliseconds, after which the request is dropped",
        reply: Some("bug_bundle"),
        ..cmd(
            "bug_bundle",
            "Capture",
            "Saves a folder for a bug report: every screen, the scene and the recent log.",
            "bug_bundle",
        )
    },
    CommandDoc {
        text: "an action, as a keybinding names it",
        ..cmd(
            "action",
            "Input",
            "Runs any keybinding action, without a key.",
            "action next_workspace",
        )
    },
    CommandDoc {
        text: "next or prev",
        ..cmd(
            "keyboard_layout",
            "Input",
            "Switches to the next or previous keyboard layout.",
            "keyboard_layout next",
        )
    },
    CommandDoc {
        text: "down, motion, up or cancel",
        args: "the touch point's slot, then x and y in logical pixels",
        ..cmd(
            "touch",
            "Input",
            "Plays a touch, as a touchscreen would.",
            "touch down 0 400 300",
        )
    },
    CommandDoc {
        args: "1 for closed, 0 for open",
        ..cmd("lid", "Input", "Plays the lid closing or opening.", "lid 1")
    },
    CommandDoc {
        text: "a size and scale, `WIDTHxHEIGHT@SCALE`",
        reply: Some("outputs"),
        ..cmd(
            "debug_output_add",
            "State",
            "Nested only: opens one more window as an output, as if a monitor were plugged in.",
            "debug_output_add 1280x800@1",
        )
    },
    CommandDoc {
        text: "the output's name",
        reply: Some("outputs"),
        ..cmd(
            "debug_output_remove",
            "State",
            "Nested only: closes an output's window, as if its monitor were unplugged. Never the last one.",
            "debug_output_remove nested-2",
        )
    },
    CommandDoc {
        text: "the output's name and a size, `NAME WIDTHxHEIGHT`",
        reply: Some("outputs"),
        ..cmd(
            "debug_output_resize",
            "State",
            "Nested only: gives an output another size. A window asks its desktop, which may choose its own.",
            "debug_output_resize nested 1000x700",
        )
    },
    CommandDoc {
        text: "on or off",
        ..cmd(
            "debug_background",
            "State",
            "Nested only: on puts Spatil in the background, as if you had switched to another desktop: it draws nothing and hears no input. off brings it back.",
            "debug_background on",
        )
    },
    CommandDoc {
        text: "down or up",
        args: "code: an evdev key or button code; 125 is the left Super key, 272 the left mouse button",
        ..cmd(
            "debug_key",
            "State",
            "Nested only: presses or lets go of a key or a mouse button, as if a device had.",
            "debug_key down 125",
        )
    },
    cmd(
        "debug_samples",
        "State",
        "Nested only: the control centre shows the design's sample data, and nothing in it reaches the computer.",
        "debug_samples",
    ),
    CommandDoc {
        reply: Some("debug_drawer"),
        ..cmd(
            "debug_drawer",
            "State",
            "Nested only: what is typed in the drawer, what it lists and what is chosen, with where each is on the screen.",
            "debug_drawer",
        )
    },
    CommandDoc {
        text: "where to write the PNG, then the output if not the first",
        ..cmd(
            "debug_picture",
            "State",
            "Without a window only, for tests: what an output shows, enlarged by the magnifier if it is on. Refused while a password is asked for.",
            "debug_picture /tmp/screen.png",
        )
    },
    CommandDoc {
        reply: Some("debug_password"),
        ..cmd(
            "debug_password",
            "State",
            "Nested only: what the question for a password says and where its parts are on the screen. Never what is typed, nor how much.",
            "debug_password",
        )
    },
    CommandDoc {
        text: "by: move by a mouse delta instead, as the real screen's mouse does; wheel: turn the wheel instead; fingers: scroll with two fingers instead",
        args: "x, y: a point in the layout of every screen, in logical pixels; with by, a delta; with wheel, notches right and up; with fingers, pixels right and up, and 0 0 lifts them",
        ..cmd(
            "debug_pointer",
            "State",
            "Nested only: moves the pointer there, as if the mouse had.",
            "debug_pointer 1900 300",
        )
    },
    CommandDoc {
        text: "swipe begin, swipe by, swipe end, pinch begin, pinch to or pinch end",
        args: "for begin, how many fingers; for swipe by, a delta in pixels; for pinch to, the gap over the gap you began with",
        ..cmd(
            "debug_gesture",
            "State",
            "Nested only: makes a trackpad gesture, one part at a time.",
            "debug_gesture 'swipe begin' 3",
        )
    },
    CommandDoc {
        text: "on or off",
        ..cmd(
            "debug_scanout_fence",
            "State",
            "Real screen only, started with [debug] scanout_fence on: off waits for the GPU on the CPU for now, on goes back to the fence. For comparing the two.",
            "debug_scanout_fence off",
        )
    },
    CommandDoc {
        text: "none, or any of: takes any, takes linear, takes nothing, refuses question, refuses flip, refuses arrival, table yes, pointer plane",
        ..cmd(
            "debug_screen",
            "State",
            "Without a window only: puts a made-up screen behind every output, which a fullscreen app's picture can go straight to. For testing what happens when a screen says yes or no.",
            "debug_screen 'takes any table yes'",
        )
    },
    CommandDoc {
        text: "on or off",
        ..cmd(
            "output_power",
            "State",
            "Turns the screen off or on. Off, any input turns it back on and goes nowhere else.",
            "output_power off",
        )
    },
];

pub const EVENTS: &[EventDoc] = &[
    EventDoc {
        name: "window_committed",
        summary: "A new window has drawn its first frame. While a script is connected it is held back for `windows.map_timeout_ms`, so the script can place it first.",
        carries: "window_id",
    },
    EventDoc {
        name: "window_closed",
        summary: "A window has closed.",
        carries: "window_id",
    },
    EventDoc {
        name: "lid",
        summary: "The lid has closed or opened.",
        carries: "closed",
    },
    EventDoc {
        name: "idle",
        summary: "Spatil's idle stage has changed: dimmed, locked, screen off, suspended, or back with you.",
        carries: "stage, reached, next, countdown, inhibited, outputs",
    },
    EventDoc {
        name: "output_power",
        summary: "A screen has gone off or come on, and why: idle, the lid, input, a client, a script or resume.",
        carries: "name, power, cause (per output)",
    },
    EventDoc {
        name: "recording",
        summary: "A recording has started, ended or failed. `state` is `started`, `ended` or `failed`.",
        carries: "state, path, title, error",
    },
    EventDoc {
        name: "tablet_mode",
        summary: "A convertible has folded into a tablet, or back.",
        carries: "on",
    },
];

/// The command a name or alias means.
pub fn command(name: &str) -> Option<&'static CommandDoc> {
    COMMANDS
        .iter()
        .find(|c| c.name == name || c.aliases.contains(&name))
}

#[cfg(test)]
#[path = "tests/catalogue.rs"]
mod tests;
