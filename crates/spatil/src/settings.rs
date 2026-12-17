//! Spatil Settings: the sections the design draws (World, Familiar, Familiar agent), on the HUD toolkit.

pub mod app;
pub mod config_edit;
#[cfg(feature = "design-fixture")]
pub mod snapshot;

use smithay::utils::{Logical, Point};

use crate::config::{ACCENTS, IDLE_CHOICES, SpatilConfig};
use crate::hud::render::panel::PanelInstance;
use crate::hud::canvas::{Align, Canvas};
use crate::hud::css3d::{self, M4};
use crate::hud::menu::{MenuNode, MenuRuntime, Toggle};
use crate::hud::widgets::Switches;
use crate::hud::widgets::{self, HitList, hex, mix, over, with_canvas_alpha};

pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 620.0;
const MAIN_X: f32 = 228.0;
const NAV: [(&str, &str); 9] = [
    ("World", "nav-world"),
    ("Familiar", "nav-familiar"),
    ("Familiar agent", "nav-agent"),
    ("Windows & motion", "nav-motion"),
    ("Navigation", "nav-navigation"),
    ("Sound", "nav-sound"),
    ("Displays", "nav-displays"),
    ("Keyboard & shortcuts", "nav-keyboard"),
    ("Startup apps", "nav-startup"),
];
const NAV_IDS: [&str; 9] = ["world", "familiar", "agent", "motion", "navigation", "sound", "displays", "keyboard", "startup"];
const CORNERS: [&str; 4] = ["top_left", "top_right", "bottom_left", "bottom_right"];
const MODELS: [&str; 2] = ["Fast", "Thorough"];
const VOICES: [&str; 2] = ["Calm voice", "Bright voice"];
const IDLE_MS: [u64; 4] = [3000, 5000, 10000, 30000];
/// Window recline's slider end, in degrees: the design puts 45° at 56%.
const RECLINE_MAX: f32 = 45.0 / 0.56;
/// The agent section is taller than the window: its main column scrolls.
const AGENT_CONTENT: f32 = 770.0 - 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    World,
    Familiar,
    Agent,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    Nav(usize),
    Style(usize),
    Slider(&'static str),
    Switch(&'static str),
    Corner(usize),
    Face(usize),
    Size(usize),
    Accent(usize),
    Dropdown(&'static str),
    Swatch(&'static str),
    Replace,
}

/// The agent section's choices; nothing backs them yet.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentValues {
    pub model: usize,
    pub agent_on: bool,
    pub answer_to_name: bool,
    pub speak: bool,
    pub voice: usize,
    pub may: [bool; 3],
    pub send_titles: bool,
}

/// What the controls show: read from spatil.toml where a key exists, the design's values
/// otherwise (and for the snapshot).
#[derive(Debug, Clone, PartialEq)]
pub struct Values {
    pub aether: bool,
    pub camera: f32,
    pub recline: f32,
    pub dof: bool,
    pub shadows: bool,
    pub floor: String,
    pub space: String,
    pub corner: usize,
    pub digital: bool,
    pub size: usize,
    pub accent: usize,
    pub idle: usize,
    pub own_shell: bool,
    pub agent: AgentValues,
}

impl Values {
    /// The design's own values (SettingsScene/Familiar/Agent.dc.html).
    pub fn design() -> Self {
        Self {
            aether: false,
            camera: 0.3,
            recline: 45.0,
            dof: true,
            shadows: true,
            floor: "#2A2A30".into(),
            space: "#0A0A0C".into(),
            corner: 3,
            digital: false,
            size: 1,
            accent: 0,
            idle: 1,
            own_shell: false,
            agent: AgentValues {
                model: 0,
                agent_on: true,
                answer_to_name: false,
                speak: true,
                voice: 0,
                may: [true, true, false],
                send_titles: true,
            },
        }
    }

    pub fn from_config(config: &SpatilConfig) -> Self {
        let mut v = Self::design();
        let shell = &config.shell;
        v.aether = config.scene_graph.mode.eq_ignore_ascii_case("aether");
        v.recline = config.scene_graph.strata.window_pitch;
        v.shadows = config.scene_graph.strata.enable_shadows;
        v.floor = config.scene_graph.strata.grid_color.clone();
        v.space = config.scene_graph.strata.void_color.clone();
        v.corner = CORNERS.iter().position(|c| shell.familiar_corner.eq_ignore_ascii_case(c)).unwrap_or(3);
        v.digital = shell.familiar_clock.eq_ignore_ascii_case("digital");
        v.accent = ACCENTS.iter().position(|(_, h)| shell.familiar_accent.eq_ignore_ascii_case(h)).unwrap_or(0);
        v.idle = IDLE_MS.iter().position(|ms| *ms == shell.idle_ms).unwrap_or(1);
        v.own_shell = !shell.familiar_enabled;
        v
    }
}

pub struct Settings {
    pub section: Section,
    pub values: Values,
    pub hits: HitList<Hit>,
    pub hovered: Option<Hit>,
    pub menu: MenuRuntime,
    pub switches: Switches,
    pub scroll: f32,
    dragging: Option<(&'static str, [f32; 4])>,
    /// Where edits go; none in the snapshot.
    pub config_path: Option<std::path::PathBuf>,
    pub font: String,
}

impl Settings {
    pub fn new(values: Values, config_path: Option<std::path::PathBuf>, font: &str) -> Self {
        Self {
            section: Section::World,
            values,
            hits: HitList::default(),
            hovered: None,
            menu: MenuRuntime::default(),
            switches: Switches::default(),
            scroll: 0.0,
            dragging: None,
            config_path,
            font: font.to_string(),
        }
    }

    fn write(&self, path: &[&str], value: toml_edit::Value) {
        let Some(file) = &self.config_path else {
            tracing::info!("settings: {} (snapshot, not written)", path.join("."));
            return;
        };
        if let Err(err) = config_edit::set_in_file(file, path, value) {
            tracing::warn!("settings: could not write {}: {err}", path.join("."));
        }
    }

    fn not_wired(&self, key: &str) {
        tracing::info!("settings: {key} not wired");
    }

    // ---- drawing ----

    pub fn draw(&mut self, c: &mut Canvas) {
        self.hits.clear();
        let window = [0.0, 0.0, WIDTH, HEIGHT];
        c.plate("window", window, 16.0, hex("#15181E"));
        // `inset 0 1px 0 rgba(255,255,255,.06)`, under the sidebar.
        let hi = over("#FFFFFF", 0.06, "#15181E");
        c.panel("window.highlight", "outline", PanelInstance::inset(window, 16.0, 0.0, 1.0, 0.0, with_canvas_alpha(c, hi)), None);
        self.draw_sidebar(c);
        match self.section {
            Section::World => self.draw_world(c),
            Section::Familiar => self.draw_familiar(c),
            Section::Agent => {
                c.begin_clip([MAIN_X, 0.0, WIDTH - MAIN_X, HEIGHT]);
                self.draw_agent(c);
                c.end_clip();
            }
        }
    }

    fn hover(&self, hit: &Hit) -> bool {
        self.hovered.as_ref() == Some(hit)
    }

    fn draw_sidebar(&mut self, c: &mut Canvas) {
        c.plate("sidebar", [0.0, 0.0, MAIN_X, HEIGHT], 16.0, hex("#111419"));
        c.plate("sidebar.square", [MAIN_X - 16.0, 0.0, 16.0, HEIGHT], 0.0, hex("#111419"));
        c.log_as("sidebar", [0.0, 0.0, MAIN_X, HEIGHT]);
        c.text("sidebar.title", "Settings", 22.0, 18.0, 15.0, 600, 0.0, hex("#F2F4F8"));
        let selected = match self.section {
            Section::World => 0,
            Section::Familiar => 1,
            Section::Agent => 2,
        };
        for (i, (label, icon)) in NAV.iter().enumerate() {
            let r = [12.0, 54.0 + 38.0 * i as f32, 204.0, 36.0];
            let on = i == selected;
            if on {
                c.plate(&format!("nav.{}", NAV_IDS[i]), r, 9.0, hex("#1F242C"));
            } else if i < 3 && self.hover(&Hit::Nav(i)) {
                c.plate(&format!("nav.{}.hover", NAV_IDS[i]), r, 9.0, hex("#1A1E24"));
                c.hit(&format!("nav.{}", NAV_IDS[i]), r);
            } else {
                c.hit(&format!("nav.{}", NAV_IDS[i]), r);
            }
            let color = if on { "#F2F4F8" } else { "#C9CFD8" };
            c.icon_with(&format!("nav.{}.icon", NAV_IDS[i]), icon, 22.0, r[1] + 9.5, &[("currentColor", color)]);
            c.text(&format!("nav.{}", NAV_IDS[i]), label, 49.0, r[1] + 9.0, 13.0, 400, 0.0, hex(color));
            self.hits.push(Hit::Nav(i), r);
        }
        c.text("sidebar.foot", "Edits ~/.config/spatil/spatil.toml", 22.0, 575.5, 12.0, 400, 0.0, hex("#9AA3AF"));
    }

    fn header(&self, c: &mut Canvas, title: &str, subtitle: &str, top: f32) {
        c.text("main.title", title, 260.0, top + 26.0, 22.0, 600, 0.0, hex("#F2F4F8"));
        c.text("main.subtitle", subtitle, 260.0, top + 60.0, 13.0, 400, 0.0, hex("#9AA3AF"));
    }

    /// A rows group: the plate and the `border-bottom` between rows of `heights`.
    fn group(&self, c: &mut Canvas, id: &str, top: f32, heights: &[f32]) {
        let h: f32 = heights.iter().sum();
        c.plate(id, [260.0, top, 668.0, h], 14.0, hex("#1A1E24"));
        let mut y = top;
        for (i, rh) in heights.iter().enumerate() {
            y += rh;
            if i + 1 < heights.len() {
                c.plate(&format!("{id}.divider.{i}"), [260.0, y - 1.0, 668.0, 1.0], 0.0, over("#FFFFFF", 0.05, "#1A1E24"));
            }
        }
    }

    fn switch(&mut self, c: &mut Canvas, id: &str, key: &'static str, x: f32, y: f32, on: bool) {
        let v = self.switches.value(key, on);
        let r = [x, y, widgets::SWITCH_W, widgets::SWITCH_H];
        widgets::switch(c, id, r, v);
        self.hits.push(Hit::Switch(key), r);
    }

    fn slider(&mut self, c: &mut Canvas, id: &str, key: &'static str, track: [f32; 4], value: f32) {
        widgets::slider(c, id, track, value);
        self.hits.push(Hit::Slider(key), [track[0] - 8.0, track[1] - 12.0, track[2] + 16.0, 30.0]);
    }

    #[allow(clippy::too_many_arguments)]
    fn row_text(&self, c: &mut Canvas, id: &str, x: f32, y: f32, title: &str, detail: Option<&str>) {
        c.text(&format!("{id}.title"), title, x, y, 13.0, 400, 0.0, hex("#F2F4F8"));
        if let Some(d) = detail {
            c.text(&format!("{id}.detail"), d, x, y + 18.0, 11.5, 400, 0.0, hex("#9AA3AF"));
        }
    }

    fn dropdown(&mut self, c: &mut Canvas, id: &str, key: &'static str, right: f32, top: f32, value: &str) {
        let hover = self.hover(&Hit::Dropdown(key));
        let r = widgets::dropdown(c, id, right, top, 32.0, 9.0, "#111419", value, 12.5, (12.0, 8.0, 10.0), ("chevron-down-12", 12.0), hover);
        self.hits.push(Hit::Dropdown(key), r);
    }

    // ---- World ----

    fn draw_world(&mut self, c: &mut Canvas) {
        self.header(c, "World", "How the space around your windows looks. Changes apply as you make them.", 0.0);
        for (i, (title, detail)) in
            [("Strata", "Windows stand on a lit floor, like a desk."), ("Aether", "Windows float in deep space, layered by depth.")]
                .into_iter()
                .enumerate()
        {
            let card = [260.0 + 342.0 * i as f32, 98.0, 326.0, 212.0];
            let chosen = (i == 1) == self.values.aether;
            c.plate(&format!("style.{i}"), card, 14.0, hex("#1A1E24"));
            // The inset ring paints under the preview, so it shows only below it.
            let ring = if chosen { (2.0, hex("#F2F4F8")) } else { (1.0, over("#FFFFFF", 0.06, "#1A1E24")) };
            c.panel(&format!("style.{i}.ring"), "outline", PanelInstance::outline(card, 14.0, ring.0, with_canvas_alpha(c, ring.1)), None);
            c.layer();
            let preview = [card[0], card[1], 326.0, 150.0];
            if i == 0 {
                self.strata_preview(c, preview);
            } else {
                self.aether_preview(c, preview);
            }
            c.layer();
            c.text(&format!("style.{i}.title"), title, card[0] + 14.0, card[1] + 162.0, 14.0, 600, 0.0, hex("#F2F4F8"));
            c.text(&format!("style.{i}.detail"), detail, card[0] + 14.0, card[1] + 183.0, 12.0, 400, 0.0, hex("#9AA3AF"));
            self.hits.push(Hit::Style(i), card);
        }
        self.group(c, "rows.group", 330.0, &[55.0, 55.0, 55.0, 55.0, 54.0]);
        self.row_text(c, "distance", 276.0, 340.5, "Camera distance", Some("How far back you stand from your windows"));
        let camera = self.values.camera;
        self.slider(c, "distance", "camera", [692.0, 354.0, 220.0, 6.0], camera);
        c.icon("recline.icon", "recline", 276.0, 398.0);
        self.row_text(c, "recline", 320.0, 395.5, "Window recline", Some("Tilt windows back toward you, like a screen on a stand"));
        let deg = format!("{}°", self.values.recline.round() as i32);
        let w = c.measure(&deg, 12.0, 400, 0.0);
        c.text("recline.value", &deg, 676.0 - w, 403.5, 12.0, 400, 0.0, hex("#9AA3AF"));
        let recline = self.values.recline / RECLINE_MAX;
        self.slider(c, "recline", "recline", [692.0, 409.0, 220.0, 6.0], recline);
        self.row_text(c, "dof", 276.0, 450.5, "Depth of field", Some("Soften windows that are far from the one you are using"));
        let (dof, shadows) = (self.values.dof, self.values.shadows);
        self.switch(c, "dof.switch", "dof", 876.0, 457.0, dof);
        self.row_text(c, "shadows", 276.0, 505.5, "Shadows on the floor", Some("Windows cast soft shadows onto the grid"));
        self.switch(c, "shadows.switch", "shadows", 876.0, 512.0, shadows);
        c.text("colours.title", "Colours", 276.0, 568.0, 13.0, 400, 0.0, hex("#F2F4F8"));
        let (floor, space) = (self.values.floor.clone(), self.values.space.clone());
        let space_w = c.measure("Space", 12.0, 400, 0.0);
        let space_x = 890.0 - 8.0 - space_w;
        c.text("colours.space.label", "Space", space_x, 568.5, 12.0, 400, 0.0, hex("#9AA3AF"));
        widgets::colour_well(c, "colours.space", [890.0, 566.0, 22.0, 22.0], 6.0, &space);
        let floor_x = space_x - 16.0 - 22.0;
        let floor_w = c.measure("Floor", 12.0, 400, 0.0);
        c.text("colours.floor.label", "Floor", floor_x - 8.0 - floor_w, 568.5, 12.0, 400, 0.0, hex("#9AA3AF"));
        widgets::colour_well(c, "colours.floor", [floor_x, 566.0, 22.0, 22.0], 6.0, &floor);
        self.hits.push(Hit::Swatch("floor"), [floor_x, 566.0, 22.0, 22.0]);
        self.hits.push(Hit::Swatch("space"), [890.0, 566.0, 22.0, 22.0]);
    }

    /// The Strata card's picture: a floor tipped `rotateX(66deg)` under `perspective: 380px`
    /// (origin 50% 0%), and three windows with their own `perspective(300px)`.
    fn strata_preview(&mut self, c: &mut Canvas, p: [f32; 4]) {
        let clip = [p[0], p[1], p[2], p[3] + 14.0];
        c.begin_clip(p);
        c.panel("style.0.preview", "plate", PanelInstance::fill(clip, 14.0, hex("#0A0A0C")).clipped(clip, 14.0), Some(hex("#0A0A0C")));
        let parent = M4::translate(p[0] as f64, p[1] as f64, 0.0).mul(&css3d::perspective(380.0, [163.0, 0.0]));
        c.log_as("style.0.preview", p);
        let floor_w = 326.0 * 1.8;
        let fm = parent.mul(&css3d::element([-130.4, 50.0], M4::rotate_x(66.0), [floor_w / 2.0, 110.0]));
        let mut line = hex("#FFFFFF");
        line[3] = 0.09;
        let floor = PanelInstance::grid([0.0, 0.0, floor_w as f32, 110.0], 0.0, 24.0, 1.0, line).over(hex("#0A0A0C")).clipped(clip, 14.0);
        c.panel_logged("style.0.floor", "projected", floor.projected(fm.plane()), css3d::bounds(&fm.corners(floor_w, 110.0)), None);
        for (j, (x, y, w, h, color, yaw)) in
            [(96.0, 36.0, 70.0, 48.0, "#242A33", 24.0), (172.0, 30.0, 80.0, 54.0, "#2B313B", 0.0), (258.0, 36.0, 70.0, 48.0, "#242A33", -24.0)]
                .into_iter()
                .enumerate()
        {
            let t = M4::perspective(300.0).mul(&M4::rotate_y(yaw)).mul(&M4::rotate_x(8.0));
            let m = parent.mul(&css3d::element([x, y], t, [w / 2.0, h / 2.0]));
            let mut shadow = hex("#000000");
            shadow[3] = 0.5;
            let local = [0.0, 0.0, w as f32, h as f32];
            c.panel(&format!("style.0.window.{j}.shadow"), "shadow", PanelInstance::shadow(local, 3.0, 0.0, 14.0, 18.0, shadow).projected(m.plane()).clipped(clip, 14.0), None);
            let plate = PanelInstance::fill(local, 3.0, hex(color)).projected(m.plane()).clipped(clip, 14.0);
            c.panel_logged(&format!("style.0.window.{j}"), "projected", plate, css3d::bounds(&m.corners(w, h)), Some(hex(color)));
        }
        c.end_clip();
    }

    /// The Aether card's picture: a two-lattice dot field and three panes at depth.
    fn aether_preview(&mut self, c: &mut Canvas, p: [f32; 4]) {
        let clip = [p[0], p[1], p[2], p[3] + 14.0];
        c.begin_clip(p);
        c.panel("style.1.preview", "plate", PanelInstance::fill(clip, 14.0, hex("#0F0F11")).clipped(clip, 14.0), Some(hex("#0F0F11")));
        c.log_as("style.1.preview", p);
        let mut far = mix(hex("#0F0F11"), [0.0; 4], 0.0);
        far = [far[0], far[1], far[2], 1.0];
        let mut d2 = [209.0f32, 209.0, 214.0].map(|v| v / 255.0);
        d2 = d2.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        let dot = |a: f32| [d2[0], d2[1], d2[2], a];
        // The second background layer lies under the first.
        c.panel("style.1.field.1", "dots", PanelInstance::dots(p, [23.0, 19.0], [15.0, 11.0], [0.8, 1.2], dot(0.4)).over(far), None);
        c.panel("style.1.field", "dots", PanelInstance::dots(p, [37.0, 29.0], [4.0, 6.0], [1.0, 1.5], dot(0.75)).over(far), None);
        for (j, (x, y, w, h, fill, fa, ring, scale, opacity)) in [
            (70.0, 40.0, 92.0, 62.0, "#1C2028", 0.92, 0.06, 0.78, 0.6),
            (150.0, 32.0, 104.0, 70.0, "#20252E", 0.95, 0.08, 1.0, 1.0),
            (236.0, 46.0, 92.0, 62.0, "#1C2028", 0.92, 0.06, 0.88, 0.8),
        ]
        .into_iter()
        .enumerate()
        {
            let (cx, cy) = (p[0] + x + w * 0.5, p[1] + y + h * 0.5);
            let r = [cx - w * scale * 0.5, cy - h * scale * 0.5, w * scale, h * scale];
            let mut ring_c = hex("#FFFFFF");
            ring_c[3] = ring * opacity;
            c.panel(&format!("style.1.window.{j}.ring"), "ring", PanelInstance::ring(r, 4.0 * scale, scale, ring_c), None);
            let mut f = hex(fill);
            f[3] = fa * opacity;
            c.panel(&format!("style.1.window.{j}"), "plate", PanelInstance::fill(r, 4.0 * scale, f), Some(hex(fill)));
        }
        c.end_clip();
    }

    // ---- Familiar ----

    fn draw_familiar(&mut self, c: &mut Canvas) {
        self.header(c, "Familiar", "The orb in the corner: your clock, your controls, and the agent you talk to.", 0.0);
        // Corner
        c.plate("corner.plate", [260.0, 98.0, 326.0, 254.0], 14.0, hex("#1A1E24"));
        c.text("corner.title", "Corner", 276.0, 114.0, 13.0, 500, 0.0, hex("#F2F4F8"));
        let screen = [276.0, 144.0, 294.0, 150.0];
        c.plate("corner.screen", screen, 8.0, hex("#0A0A0C"));
        let ring = over("#FFFFFF", 0.10, "#0A0A0C");
        c.panel("corner.screen.ring", "outline", PanelInstance::outline(screen, 8.0, 1.0, with_canvas_alpha(c, ring)), None);
        for (i, (x, y)) in [(286.0, 154.0), (538.0, 154.0), (286.0, 262.0), (538.0, 262.0)].into_iter().enumerate() {
            let r = [x, y, 22.0, 22.0];
            if i == self.values.corner {
                let big = [x - 2.0, y - 2.0, 26.0, 26.0];
                c.panel(&format!("corner.{i}.ring"), "ring", PanelInstance::ring(big, 13.0, 1.5, with_canvas_alpha(c, hex("#F2F4F8"))), None);
                c.plate(&format!("corner.{i}"), big, 13.0, hex("#12161C"));
                c.plate("corner.selected.dot", [x + 9.5, y + 9.5, 3.0, 3.0], 1.5, hex("#4A90E2"));
            } else {
                c.panel(&format!("corner.{i}"), "outline", PanelInstance::outline(r, 11.0, 1.5, with_canvas_alpha(c, hex("#3A404A"))), None);
            }
            self.hits.push(Hit::Corner(i), r);
        }
        c.paragraph("corner.hint", "You can also drag the orb to any corner. A bar from another shell pushes it clear automatically.", 276.0, 306.0, 294.0, 11.5, 400, 15.0, hex("#9AA3AF"), Align::Left);
        // Clock face
        c.plate("face.plate", [602.0, 98.0, 326.0, 254.0], 14.0, hex("#1A1E24"));
        c.text("face.title", "Clock face", 618.0, 114.0, 13.0, 500, 0.0, hex("#F2F4F8"));
        for i in 0..2 {
            let r = [618.0 + 152.0 * i as f32, 144.0, 142.0, 150.0];
            let chosen = (i == 1) == self.values.digital;
            let ring = if chosen { Some((2.0, hex("#F2F4F8"))) } else { Some((1.0, over("#FFFFFF", 0.06, "#0F1216"))) };
            widgets::card(c, &format!("face.{i}"), r, 10.0, hex("#0F1216"), ring);
            let label = if i == 0 { "Analog" } else { "Digital" };
            let w = c.measure(label, 12.0, 400, 0.0);
            c.text(&format!("face.{i}.label"), label, r[0] + (142.0 - w) * 0.5, 243.5, 12.0, 400, 0.0, hex(if chosen { "#F2F4F8" } else { "#C9CFD8" }));
            self.hits.push(Hit::Face(i), r);
        }
        c.icon("face.0.orb", "face-analog", 661.0, 177.5);
        let disc = [813.0, 177.5, 56.0, 56.0];
        c.plate("face.1.orb", disc, 28.0, hex("#12161C"));
        let ring = over("#FFFFFF", 0.10, "#12161C");
        c.panel("face.1.orb.ring", "outline", PanelInstance::outline(disc, 28.0, 1.0, with_canvas_alpha(c, ring)), None);
        let accent = ACCENTS[self.values.accent].1;
        let tw = c.measure("14:32", 14.0, 500, 0.0);
        c.text("face.1.orb", "14:32", disc[0] + (56.0 - tw) * 0.5, 196.0, 14.0, 500, 0.0, hex(accent));
        c.paragraph("face.hint", "Either way, your cursor becomes the second hand when you step away.", 618.0, 306.0, 294.0, 11.5, 400, 15.0, hex("#9AA3AF"), Align::Left);
        // Rows
        self.group(c, "rows.group", 372.0, &[53.0, 53.0, 53.0, 60.0]);
        c.text("size.title", "Size", 276.0, 389.0, 13.0, 400, 0.0, hex("#F2F4F8"));
        let labels = ["Small", "Medium", "Large"];
        let widths: Vec<f32> = labels.iter().map(|l| c.measure(l, 12.0, 400, 0.0) + 24.0).collect();
        let track_w = 6.0 + widths.iter().sum::<f32>() + 3.0 * 2.0;
        let track = [912.0 - track_w, 381.0, track_w, 34.0];
        let segs = widgets::segment_rects(track, 3, 3.0, 3.0, 28.0, Some(&widths));
        widgets::segmented(c, "size", track, 10.0, "#111419", &segs, 8.0, self.values.size, "#2B3037");
        for (i, (label, r)) in labels.iter().zip(&segs).enumerate() {
            let color = hex(if i == self.values.size { "#F2F4F8" } else { "#9AA3AF" });
            c.text(&format!("size.{i}"), label, r[0] + 12.0, r[1] + 5.5, 12.0, 400, 0.0, color);
            self.hits.push(Hit::Size(i), *r);
        }
        c.text("accent.title", "Accent", 276.0, 442.0, 13.0, 400, 0.0, hex("#F2F4F8"));
        for (i, (_, hexs)) in ACCENTS.iter().enumerate() {
            let r = [762.0 + 32.0 * i as f32, 440.0, 22.0, 22.0];
            widgets::swatch(c, &format!("accent.{i}"), r, hex(hexs), i == self.values.accent, hex("#1A1E24"));
            self.hits.push(Hit::Accent(i), r);
        }
        c.text("clock.title", "Become a clock after", 276.0, 495.0, 13.0, 400, 0.0, hex("#F2F4F8"));
        let idle = IDLE_CHOICES[self.values.idle];
        self.dropdown(c, "clock.dropdown", "idle", 912.0, 488.0, idle);
        c.text("own.title", "Use my own shell instead", 276.0, 542.95, 13.0, 400, 0.0, hex("#F2F4F8"));
        c.paragraph("own.detail", "Hide Familiar and let QuickShell, waybar or ags take over. They run here unchanged.", 276.0, 562.95, 584.0, 11.5, 400, 16.1, hex("#9AA3AF"), Align::Left);
        let own = self.values.own_shell;
        self.switch(c, "own.switch", "own", 876.0, 551.0, own);
    }

    // ---- Familiar agent ----

    fn draw_agent(&mut self, c: &mut Canvas) {
        let dy = -self.scroll;
        self.header(c, "Familiar agent", "Arrange your world by asking. It always shows a plan first.", dy);
        let a = self.values.agent.clone();
        self.switch(c, "agent.switch", "agent", 892.0, 32.0 + dy, a.agent_on);
        // Model and key
        self.group(c, "model.group", 96.0 + dy, &[53.0, 52.0]);
        c.text("model.title", "Model", 276.0, 113.0 + dy, 13.0, 400, 0.0, hex("#F2F4F8"));
        self.dropdown(c, "model.dropdown", "model", 912.0, 106.0 + dy, MODELS[a.model]);
        let status = "Gemini · connected";
        let dropdown_x = self.hits.rect_of(|h| *h == Hit::Dropdown("model")).map_or(845.98, |r| r[0]);
        let sw = c.measure(status, 12.5, 400, 0.0);
        c.text("model.status", status, dropdown_x - 16.0 - sw, 113.5 + dy, 12.5, 400, 0.0, hex("#9AA3AF"));
        c.text("key.title", "API key", 276.0, 166.0 + dy, 13.0, 400, 0.0, hex("#F2F4F8"));
        let replace_w = c.measure("Replace", 12.5, 400, 0.0) + 24.0;
        let replace = [912.0 - replace_w, 159.0 + dy, replace_w, 32.0];
        let field = [replace[0] - 16.0 - 220.0, 159.0 + dy, 220.0, 32.0];
        c.plate("key.field", field, 9.0, hex("#111419"));
        // The key itself is never shown or written: 22 bullets, as the design masks it.
        c.text("key.field.text", &"\u{2022}".repeat(22), field[0] + 12.0, field[1] + 7.5, 12.5, 400, 2.0, hex("#C9CFD8"));
        let hover = self.hover(&Hit::Replace);
        widgets::button(c, "key.replace", replace, 9.0, widgets::Style::Icon(Some("#2B3037")), "", 0.0, 0, hover);
        c.text("key.replace", "Replace", replace[0] + 12.0, replace[1] + 7.5, 12.5, 400, 0.0, hex("#F2F4F8"));
        self.hits.push(Hit::Replace, replace);
        // Voice
        c.text("voice.label", "Voice", 264.0, 219.0 + dy, 12.0, 500, 0.0, hex("#9AA3AF"));
        self.group(c, "voice.group", 244.0 + dy, &[49.0, 58.0, 48.0]);
        c.text("talk.title", "Talk", 276.0, 259.0 + dy, 13.0, 400, 0.0, hex("#F2F4F8"));
        let talk = "Hold the orb, or hold Super Space";
        let tw = c.measure(talk, 12.5, 400, 0.0);
        c.text("talk.value", talk, 912.0 - tw, 259.5 + dy, 12.5, 400, 0.0, hex("#9AA3AF"));
        c.text("name.title", "Answer to its name", 276.0, 304.0 + dy, 13.0, 400, 0.0, hex("#F2F4F8"));
        let note = "Say \"Familiar\" to start. Listening for the name happens on this computer.";
        c.text("name.detail", note, 276.0, 324.0 + dy, 11.5, 400, 0.0, hex("#9AA3AF"));
        self.switch(c, "name.switch", "name", 876.0, 311.5 + dy, a.answer_to_name);
        c.text("speak.title", "Speak answers aloud", 276.0, 366.0 + dy, 13.0, 400, 0.0, hex("#F2F4F8"));
        self.switch(c, "speak.switch", "speak", 876.0, 365.0 + dy, a.speak);
        self.dropdown(c, "speak.dropdown", "voice", 860.0, 359.0 + dy, VOICES[a.voice]);
        // May do without asking
        c.text("may.label", "May do without asking", 264.0, 417.0 + dy, 12.0, 500, 0.0, hex("#9AA3AF"));
        self.group(c, "may.group", 442.0 + dy, &[49.0, 49.0, 49.0, 48.0]);
        for (i, (title, key)) in [("Move, group and turn windows", "may0"), ("Move the view", "may1"), ("Open apps", "may2")].into_iter().enumerate() {
            let y = 442.0 + dy + 49.0 * i as f32;
            c.text(&format!("may.{i}.title"), title, 276.0, y + 15.0, 13.0, 400, 0.0, hex("#F2F4F8"));
            self.switch(c, &format!("may.{i}.switch"), key, 876.0, y + 14.0, a.may[i]);
        }
        c.text("close.title", "Close windows", 276.0, 604.0 + dy, 13.0, 400, 0.0, hex("#F2F4F8"));
        let always = "Always asks";
        let aw = c.measure(always, 12.0, 400, 0.0);
        c.text("close.value", always, 912.0 - aw, 604.5 + dy, 12.0, 400, 0.0, hex("#9AA3AF"));
        c.icon("close.lock", "lock-small", 912.0 - aw - 6.0 - 13.0, 606.5 + dy);
        // What leaves this computer
        c.text("leaves.label", "What leaves this computer", 264.0, 655.0 + dy, 12.0, 500, 0.0, hex("#9AA3AF"));
        self.group(c, "leaves.group", 680.0 + dy, &[58.0]);
        self.row_text(c, "leaves", 276.0, 691.5 + dy, "Window titles and positions", Some("So it knows which window is which. What is inside your windows is never sent."));
        self.switch(c, "leaves.switch", "leaves", 876.0, 699.0 + dy, a.send_titles);
    }

    // ---- input ----

    pub fn motion(&mut self, p: Point<f64, Logical>) {
        if self.menu.is_open() {
            let row = self.menu.row_at(p);
            self.menu.highlight(row);
        }
        self.hovered = self.hits.at(p);
        if let Some((key, track)) = self.dragging {
            let v = widgets::slider_value_at(track, p.x as f32);
            self.set_slider(key, v);
        }
    }

    pub fn scroll_by(&mut self, notches: f32) {
        if self.section == Section::Agent {
            self.scroll = (self.scroll - notches * 40.0).clamp(0.0, (AGENT_CONTENT + 32.0 - HEIGHT).max(0.0));
        }
    }

    pub fn press(&mut self, p: Point<f64, Logical>) {
        if self.menu.is_open() {
            match self.menu.row_at(p) {
                Some(i) => self.choose(i),
                None => self.menu.close(),
            }
            return;
        }
        let Some(hit) = self.hits.at(p) else { return };
        match hit {
            Hit::Nav(i) => match i {
                0 => self.section = Section::World,
                1 => self.section = Section::Familiar,
                2 => {
                    self.section = Section::Agent;
                    self.scroll = 0.0;
                }
                other => tracing::info!("settings: {} not designed", NAV[other].0),
            },
            Hit::Style(i) => {
                self.values.aether = i == 1;
                self.write(&["scene_graph", "mode"], (if i == 1 { "aether" } else { "strata" }).into());
            }
            Hit::Slider(key) => {
                if let Some(r) = self.hits.rect_of(|h| *h == Hit::Slider(key)) {
                    let track = [r[0] + 8.0, r[1], r[2] - 16.0, r[3]];
                    self.dragging = Some((key, track));
                    self.set_slider(key, widgets::slider_value_at(track, p.x as f32));
                }
            }
            Hit::Switch(key) => self.toggle(key),
            Hit::Corner(i) => {
                self.values.corner = i;
                self.write(&["shell", "familiar_corner"], CORNERS[i].into());
            }
            Hit::Face(i) => {
                self.values.digital = i == 1;
                self.write(&["shell", "familiar_clock"], (if i == 1 { "digital" } else { "analog" }).into());
            }
            Hit::Size(i) => {
                self.values.size = i;
                self.not_wired("shell.familiar_size (sizes are not defined yet)");
            }
            Hit::Accent(i) => {
                self.values.accent = i;
                self.write(&["shell", "familiar_accent"], ACCENTS[i].1.into());
            }
            Hit::Dropdown(key) => self.open_dropdown(key),
            Hit::Swatch(key) => self.not_wired(&format!("colours.{key}")),
            Hit::Replace => self.not_wired("agent API key (never written here)"),
        }
    }

    pub fn release(&mut self) {
        self.dragging = None;
    }

    fn set_slider(&mut self, key: &str, v: f32) {
        match key {
            "camera" => {
                self.values.camera = v;
                self.not_wired("scene_graph.strata.camera_distance (no range defined)");
            }
            "recline" => {
                let deg = (v * RECLINE_MAX).round();
                self.values.recline = deg;
                self.write(&["scene_graph", "strata", "window_pitch"], (deg as f64).into());
            }
            _ => {}
        }
    }

    fn toggle(&mut self, key: &str) {
        let v = &mut self.values;
        match key {
            "dof" => {
                v.dof = !v.dof;
                self.not_wired("depth of field");
            }
            "shadows" => {
                v.shadows = !v.shadows;
                let on = v.shadows;
                self.write(&["scene_graph", "strata", "enable_shadows"], on.into());
            }
            "own" => {
                v.own_shell = !v.own_shell;
                let enabled = !v.own_shell;
                self.write(&["shell", "familiar_enabled"], enabled.into());
            }
            "agent" => {
                v.agent.agent_on = !v.agent.agent_on;
                self.not_wired("agent.enabled");
            }
            "name" => {
                v.agent.answer_to_name = !v.agent.answer_to_name;
                self.not_wired("agent.wake_word");
            }
            "speak" => {
                v.agent.speak = !v.agent.speak;
                self.not_wired("agent.speak");
            }
            "leaves" => {
                v.agent.send_titles = !v.agent.send_titles;
                self.not_wired("agent.send_titles");
            }
            k if k.starts_with("may") => {
                let i: usize = k[3..].parse().unwrap_or(0);
                v.agent.may[i] = !v.agent.may[i];
                self.not_wired(&format!("agent.may.{i}"));
            }
            _ => {}
        }
    }

    fn options(key: &str) -> &'static [&'static str] {
        match key {
            "model" => &MODELS,
            "voice" => &VOICES,
            _ => &IDLE_CHOICES,
        }
    }

    fn open_dropdown(&mut self, key: &'static str) {
        let selected = match key {
            "model" => self.values.agent.model,
            "voice" => self.values.agent.voice,
            _ => self.values.idle,
        };
        let children = Self::options(key)
            .iter()
            .enumerate()
            .map(|(i, label)| MenuNode { id: i as i32, label: label.to_string(), toggle: Some(Toggle::Radio(i == selected)), ..MenuNode::default() })
            .collect();
        let anchor = self.hits.rect_of(|h| *h == Hit::Dropdown(key)).unwrap_or([0.0; 4]);
        let root = MenuNode { children, submenu: true, ..MenuNode::default() };
        self.menu.open_root(key.to_string(), format!("settings:{key}"), root, anchor);
    }

    fn choose(&mut self, index: usize) {
        let Some(key) = self.menu.open_menu().map(|o| o.key.clone()) else { return };
        self.menu.close();
        match key.as_str() {
            "model" => {
                self.values.agent.model = index.min(MODELS.len() - 1);
                self.not_wired("agent.model");
            }
            "voice" => {
                self.values.agent.voice = index.min(VOICES.len() - 1);
                self.not_wired("agent.voice");
            }
            _ => {
                self.values.idle = index.min(IDLE_CHOICES.len() - 1);
                match IDLE_MS.get(self.values.idle) {
                    Some(ms) => self.write(&["shell", "idle_ms"], (*ms as i64).into()),
                    None => self.not_wired("shell.idle_ms = never"),
                }
            }
        }
    }

    pub fn tick(&mut self, dt_ms: f32, stiffness: f32, damping: f32) {
        self.switches.tick(stiffness, damping, dt_ms / 1000.0);
        let zone = [0.0, 0.0, WIDTH, HEIGHT];
        let font = self.font.clone();
        self.menu.tick_in(dt_ms, &font, 13.0, zone);
    }
}
