//! The card-open agent: typing (`AgentAsk`), the plan (`AgentPlan`), the run
//! (`AgentRun`), and the card-open voice flow (`VoiceCard`), driving the agent's phases.

use spatil_config::{AGENT_NAME, Corner};
use spatil_hud::canvas::{Align, Canvas, Run, Tag};
use spatil_hud::icons::NONE;
use spatil_hud::render::panel::PanelInstance;
use spatil_hud::tone::{Edge, Tone, paint};
use spatil_hud::widgets::{self, Step, Style, TextInput, over, with_canvas_alpha};
use spatil_hud::size::{LINE, corner, gap, height, pad, text, width};

use crate::agent::AgentPhase;
use crate::card::{Panel, Target};
use crate::sample::Inline;
use crate::panels::{self, HeadEnd};
use crate::Shell;

const GAP: f32 = 14.0;
/// How long the card's stand-in agent thinks before the plan, and spends on each step.
pub const THINK_MS: f32 = 1500.0;
pub const STEP_MS: f32 = 1500.0;
const INTRO: &str = "Tell me what to do with your windows, the view, or your apps. I show you the plan before anything moves.";
const ASK_HINT: &str = "Typing mode: tap Super Space, or start typing while it listens. Hold the orb to talk instead.";
const PLAN_NOTE: &str = "Nothing is closed or opened. You can undo it afterwards.";
const RUN_NOTE: &str = "You can close this; the arc on the orb keeps time. When it finishes, the card offers Undo for 30 seconds.";
/// The card's dim under the voice flow: CSS `opacity: 0.3` over the card's own colour.
pub const VOICE_DIM: f32 = 0.7;

/// Where the card's agent flow is, timed on `dt`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Flow {
    #[default]
    None,
    Thinking(f32),
    Running { step: usize, ms: f32 },
}

#[derive(Default)]
pub struct AskUi {
    pub input: TextInput,
    pub focused: bool,
    pub flow: Flow,
    pub hovered_suggestion: Option<usize>,
}

fn line_count(font: &str, text: &str, size: f32, weight: u16, width: f32) -> usize {
    spatil_hud::canvas::layout_flow(&[Run::text(text, weight, [1.0; 4])], font, size, width).last().map_or(1, |f| f.line + 1)
}

fn plan_runs(step: &[Inline], i: usize) -> Vec<Run> {
    let tag = Tag { fill: Tone::Key.rgba(), pad: 7.0, height: 21.0, radius: 6.0 };
    let (mut tags, mut strongs) = (0, 0);
    step.iter()
        .map(|part| match part {
            Inline::Text(t) => Run::text(t.clone(), 400, Tone::Text.rgba()),
            Inline::Strong(t) => {
                strongs += 1;
                Run::text(t.clone(), 500, Tone::Text.rgba()).id(format!("step.{i}.strong.{}", strongs - 1))
            }
            Inline::Tag(t) => {
                tags += 1;
                Run::text(t.clone(), 400, Tone::Text.rgba()).tag(tag).id(format!("step.{i}.tag.{}", tags - 1))
            }
        })
        .collect()
}

/// A run step in its state's style: done is quiet with its names lit, current is medium,
/// pending is faint.
fn run_runs(step: &[Inline], i: usize, state: Step) -> Vec<Run> {
    let mut strongs = 0;
    step.iter()
        .map(|part| {
            let (text, strong) = match part {
                Inline::Text(t) | Inline::Tag(t) => (t.clone(), false),
                Inline::Strong(t) => (t.clone(), true),
            };
            let (weight, color) = match (state, strong) {
                (Step::Done, true) => (400, Tone::Text),
                (Step::Done, false) => (400, Tone::Quiet),
                (Step::Current, _) => (500, Tone::Text),
                (Step::Pending, _) => (400, Tone::Later),
            };
            let run = Run::text(text, weight, paint(color));
            if strong && state == Step::Done {
                strongs += 1;
                run.id(format!("step.{i}.strong.{}", strongs - 1))
            } else {
                run
            }
        })
        .collect()
}

impl Shell {
    // ---- heights ----

    fn ask_sections(&self) -> Vec<(u8, f32)> {
        let font = &self.theme.font;
        let intro = 19.5 * line_count(font, INTRO, 13.0, 400, 344.0) as f32;
        vec![(0, 40.0), (1, intro), (2, 21.0 + 2.0 + 51.0 * 3.0 + 2.0 * 2.0), (3, 46.0 + 6.0 + 30.0), (9, 56.0)]
    }

    fn plan_sections(&self) -> Vec<(u8, f32)> {
        let font = &self.theme.font;
        let asked = 19.0 + 19.5 * line_count(font, &self.demo.request, 13.0, 400, 344.0) as f32;
        vec![(0, 40.0), (1, asked), (2, self.plan_plate_height()), (3, 40.0), (9, 56.0)]
    }

    fn plan_step_heights(&self) -> Vec<f32> {
        let font = self.theme.font.clone();
        self.demo
            .plan
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let lines = spatil_hud::canvas::layout_flow(&plan_runs(s, i), &font, text::ROW, 288.0).last().map_or(1, |f| f.line + 1);
                21.25 * lines as f32
            })
            .collect()
    }

    fn plan_plate_height(&self) -> f32 {
        let steps = self.plan_step_heights();
        14.0 + 15.0 + 12.0 + steps.iter().sum::<f32>() + 12.0 * (steps.len() as f32 - 1.0).max(0.0) + 12.0 + 26.0 + 12.0
    }

    fn run_sections(&self) -> Vec<(u8, f32)> {
        let font = &self.theme.font;
        let n = self.demo.run.len() as f32;
        let plate = 14.0 + 15.0 + 12.0 + 20.0 * n + 12.0 * (n - 1.0).max(0.0) + 14.0;
        let note = 17.25 * line_count(font, RUN_NOTE, 11.5, 400, 344.0) as f32;
        vec![(0, 40.0), (1, plate), (2, note), (3, 36.0), (9, 56.0)]
    }

    pub fn agent_panel_height(&self, panel: Panel) -> f32 {
        let s = match panel {
            Panel::AgentAsk => self.ask_sections(),
            Panel::AgentPlan => self.plan_sections(),
            _ => self.run_sections(),
        };
        panels::height(&s.iter().map(|(_, h)| *h).collect::<Vec<_>>(), GAP)
    }

    // ---- drawing ----

    pub fn draw_agent_panel(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, panel: Panel) {
        let sections = match panel {
            Panel::AgentAsk => self.ask_sections(),
            Panel::AgentPlan => self.plan_sections(),
            _ => self.run_sections(),
        };
        let x0 = card[0];
        let date = self.control_data().date;
        for (section, top, h) in panels::place(corner, card, &sections, 9, GAP) {
            if section == 9 {
                self.draw_foot(c, x0, top, corner, &date, false);
                continue;
            }
            match (panel, section) {
                (Panel::AgentRun, 0) => self.panel_head(c, x0, top, AGENT_NAME, HeadEnd::None),
                (_, 0) => self.panel_head(c, x0, top, AGENT_NAME, HeadEnd::Action("History")),
                (Panel::AgentAsk, 1) => {
                    c.paragraph("intro", INTRO, x0 + pad::LABEL, top, 344.0, text::NORMAL, 400, 19.5, Tone::Soft.rgba(), Align::Left);
                }
                (Panel::AgentAsk, 2) => self.draw_suggestions(c, x0, top),
                (Panel::AgentAsk, 3) => self.draw_ask_field(c, x0, top),
                (Panel::AgentPlan, 1) => {
                    c.text("asked.label", "You asked", x0 + pad::LABEL, top, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
                    let request = self.demo.request.clone();
                    c.paragraph("asked.text", &request, x0 + pad::LABEL, top + 19.0, 344.0, text::NORMAL, 400, 19.5, Tone::Text.rgba(), Align::Left);
                }
                (Panel::AgentPlan, 2) => self.draw_plan(c, x0, top, h),
                (Panel::AgentPlan, 3) => {
                    let change_w = c.measure("Change", text::NORMAL, 500, 0.0) + 2.0 * pad::CARD_BUTTON;
                    let change = [x0 + 364.0 - change_w, top, change_w, height::CARD_BUTTON];
                    let doit = [x0 + pad::CARD, top, change[0] - gap::BUTTONS - (x0 + pad::CARD), height::CARD_BUTTON];
                    widgets::button(c, "doit", doit, corner::CARD_BUTTON, Style::Primary, "Do it", text::NORMAL, 600, false);
                    let hover = self.hovering(&Target::PlanChange);
                    widgets::button(c, "change", change, corner::CARD_BUTTON, Style::Icon(Some(Tone::Key)), "Change", text::NORMAL, 500, hover);
                    self.card.hits.push(Target::PlanDoIt, doit);
                    self.card.hits.round(doit, corner::CARD_BUTTON);
                    self.card.hits.push(Target::PlanChange, change);
                    self.card.hits.round(change, corner::CARD_BUTTON);
                }
                (Panel::AgentRun, 1) => self.draw_run(c, x0, top, h),
                (Panel::AgentRun, 2) => {
                    c.paragraph("run.note", RUN_NOTE, x0 + pad::LABEL, top, 344.0, text::DETAIL, 400, 17.25, Tone::Quiet.rgba(), Align::Left);
                }
                (Panel::AgentRun, 3) => {
                    let w = c.measure("Stop", text::ROW, 500, 0.0) + 32.0;
                    let r = [x0 + 364.0 - w, top, w, height::BANNER_BUTTON];
                    let hover = self.hovering(&Target::RunStop);
                    widgets::button(c, "stop", r, corner::PLAN_BUTTON, Style::Icon(Some(Tone::Key)), "Stop", text::ROW, 500, hover);
                    self.card.hits.push(Target::RunStop, r);
                    self.card.hits.round(r, corner::PLAN_BUTTON);
                }
                _ => {}
            }
        }
    }

    fn draw_suggestions(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        widgets::section_label(c, "try", x0 + pad::LABEL, top, x0 + 362.0, "Try", false, None);
        // The design lights the first suggestion; hovering moves the light.
        let lit = self.card.ask.hovered_suggestion.unwrap_or(0);
        for (i, s) in self.demo.suggestions.clone().iter().enumerate() {
            let r = [x0 + pad::CARD, top + 23.0 + 53.0 * i as f32, width::PLATE, 51.0];
            if i == lit {
                c.plate(&format!("suggestion.{i}"), r, corner::ROW, Tone::Plate);
            } else {
                c.hit(&format!("suggestion.{i}"), r);
                c.edge(r, corner::ROW, Edge::Plain);
            }
            self.card.hits.push(Target::AskSuggestion(i), r);
            self.card.hits.round(r, corner::ROW);
            // The design's glyphs shrink as flex items beside the text (15.59, 15.2, 13.34 wide).
            let icon_w = [15.59, 15.2, 13.34].get(i).copied().unwrap_or(16.0);
            c.icon_in(&format!("suggestion.{i}.icon"), s.icon, [x0 + 28.0, r[1] + 17.5, icon_w, 16.0], &NONE);
            let tx = x0 + 28.0 + icon_w + 12.0;
            c.paragraph(&format!("suggestion.{i}.text"), &s.text, tx, r[1] + 8.0, x0 + 352.0 - tx, text::ROW, 400, 17.5, Tone::Text.rgba(), Align::Left);
        }
    }

    fn draw_ask_field(&mut self, c: &mut Canvas, x0: f32, top: f32) {
        let field = [x0 + pad::CARD, top, width::PLATE, 46.0];
        c.plate("ask.field", field, corner::PLATE, Tone::Well);
        if self.card.ask.focused && !self.ringed(&Target::AskField) {
            let ring = Tone::AccentLine.rgba();
            c.panel("ask.field.ring", "outline", PanelInstance::outline(field, corner::PLATE, 1.5, with_canvas_alpha(c, ring)), Some(ring));
        }
        self.card.hits.push(Target::AskField, field);
        self.card.hits.round(field, corner::PLATE);
        let input = self.card.ask.input.clone();
        let text_rect = [x0 + 30.0, top, 286.0, 46.0];
        let (h, _) = spatil_hud::text::css_box(&c.font, text::NORMAL, 400);
        let ty = top + (46.0 - h) * 0.5;
        // A long request scrolls so the caret stays in view.
        let before: String = input.text.chars().take(input.cursor()).collect();
        let caret_x = c.measure(&before, text::NORMAL, 400, 0.0);
        let scroll = (caret_x - (text_rect[2] - 2.0)).max(0.0);
        c.note("ask.text", "input", [text_rect[0], top + 14.5, text_rect[2], 17.0], None, 0.0);
        c.begin_clip(text_rect);
        c.text("ask.text", &input.text, text_rect[0] - scroll, ty, text::NORMAL, 400, 0.0, Tone::Text.rgba());
        if self.card.ask.focused {
            c.caret("ask.caret", [text_rect[0] - scroll + caret_x, ty, 1.0, h]);
        }
        c.end_clip();
        let send = [x0 + 324.0, top + 6.0, 34.0, 34.0];
        widgets::button(c, "ask.send", send, 10.0, Style::Primary, "", 0.0, 0, false);
        c.icon("ask.send.icon", "send", send[0] + 9.0, send[1] + 9.0);
        self.card.hits.push(Target::AskSend, send);
        self.card.hits.round(send, 10.0);
        c.paragraph("ask.hint", ASK_HINT, x0 + 20.0, top + 52.0, 340.0, text::LABEL, 400, 15.0, Tone::Quiet.rgba(), Align::Left);
    }

    fn draw_plan(&mut self, c: &mut Canvas, x0: f32, top: f32, h: f32) {
        widgets::group(c, "plan.plate", x0, top, h);
        widgets::section_label(c, "plan", x0 + 30.0, top + 14.0, x0 + 350.0, "Plan", false, None);
        let mut y = top + 41.0;
        let heights = self.plan_step_heights();
        for (i, step) in self.demo.plan.clone().iter().enumerate() {
            let circle = [x0 + 30.0, y, 20.0, 20.0];
            let ring = Tone::Hollow.rgba();
            c.panel(&format!("step.{i}.number"), "outline", PanelInstance::outline(circle, 10.0, 1.5, with_canvas_alpha(c, ring)), Some(ring));
            let n = (i + 1).to_string();
            let nw = c.measure(&n, text::LABEL, 600, 0.0);
            c.text(&format!("step.{i}.number"), &n, circle[0] + (20.0 - nw) * 0.5, y + 2.5, text::LABEL, 600, 0.0, Tone::Soft.rgba());
            c.flow(&format!("step.{i}.text"), &plan_runs(step, i), x0 + 62.0, y, 288.0, text::ROW, 21.25, Align::Left);
            y += heights.get(i).copied().unwrap_or(21.25) + 12.0;
        }
        let note_top = y;
        c.plate("plan.note.rule", [x0 + 30.0, note_top, 320.0, LINE], 0.0, over(Tone::White, 0.06, Tone::Plate));
        c.text("plan.note", PLAN_NOTE, x0 + 30.0, note_top + 11.0, text::DETAIL, 400, 0.0, Tone::Quiet.rgba());
    }

    fn run_step(&self) -> usize {
        match self.card.ask.flow {
            Flow::Running { step, .. } => step,
            _ => match self.agent.phase() {
                AgentPhase::Working { step, .. } => (step as usize).saturating_sub(1),
                _ => 0,
            },
        }
    }

    fn draw_run(&mut self, c: &mut Canvas, x0: f32, top: f32, h: f32) {
        widgets::group(c, "run.plate", x0, top, h);
        let total = self.demo.run.len();
        let current = self.run_step().min(total.saturating_sub(1));
        let label = format!("Working · {} of {}", current + 1, total);
        widgets::section_label(c, "run", x0 + 30.0, top + 14.0, x0 + 350.0, &label, false, None);
        let watch = "Watch the world behind";
        let ww = c.measure(watch, text::LABEL, 400, 0.0);
        c.text("run.watch", watch, x0 + 350.0 - ww, top + 14.0, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
        for (i, step) in self.demo.run.clone().iter().enumerate() {
            let y = top + 41.0 + 32.0 * i as f32;
            let state = widgets::step_of(i, current);
            widgets::step_mark(c, &format!("step.{i}"), [x0 + 30.0, y, 20.0, 20.0], state);
            c.flow(&format!("step.{i}.text"), &run_runs(step, i, state), x0 + 62.0, y, 288.0, text::ROW, 20.0, Align::Left);
        }
    }

    // ---- the card-open voice flow (VoiceCard) ----

    /// Holding the orb with the card open: the transcript takes the time's place and the rest
    /// of the card steps back.
    pub fn voice_in_card(&self) -> bool {
        matches!(self.agent.phase(), AgentPhase::Listening | AgentPhase::Thinking) && self.card.ask.flow == Flow::None
    }

    /// The Foot while the voice flow runs: the state line and the newest words, right-aligned
    /// up to the orb, with a caret while listening.
    pub fn draw_voice_foot(&mut self, c: &mut Canvas, x0: f32, top: f32, corner: Corner) {
        let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
        let listening = self.agent.phase() == AgentPhase::Listening;
        let col_x = if left { x0 + 80.0 } else { x0 + pad::CARD };
        let col_w = 284.0;
        let label = if listening { "Listening · let go to send · or start typing" } else { "Thinking" };
        c.text("voice.label", label, col_x, top + 9.5, text::LABEL, 400, 0.0, Tone::Quiet.rgba());
        let caret = if listening { 3.5 } else { 0.0 };
        let (tail, tw) = spatil_hud::text::fit_tail(&self.agent.transcript, &c.font, text::TITLE, 400, col_w - caret);
        let color = paint(if listening { Tone::Text } else { Tone::Quiet });
        let tx = col_x + col_w - caret - tw;
        c.text("voice.transcript", &tail, tx, top + 26.5, text::TITLE, 400, 0.0, color);
        if listening {
            c.plate("voice.caret", [col_x + col_w - 1.5, top + 29.5, 1.5, 16.0], 0.0, Tone::Text);
        }
    }

    /// The dim over the card's content above the Foot: the card's own colour at `VOICE_DIM`,
    /// eased. The Foot (and the orb in it) stays lit.
    pub fn draw_voice_dim(&mut self, c: &mut Canvas, card: [f32; 4], corner: Corner, amount: f32) {
        if amount <= 0.001 {
            return;
        }
        let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
        // Half the gap above the Foot is still content; the Foot row is 56 inside padding 12.
        let content = if bottom {
            [card[0], card[1], card[2], card[3] - 12.0 - 56.0 - 7.0]
        } else {
            [card[0], card[1] + 12.0 + 56.0 + 7.0, card[2], card[3] - 12.0 - 56.0 - 7.0]
        };
        let r = crate::card::RADIUS;
        // Round only the card's own corners: the plate runs on under the clip.
        let plate = if bottom { [card[0], card[1], card[2], content[3] + r] } else { [card[0], content[1] - r, card[2], content[3] + r] };
        c.layer();
        c.begin_clip(content);
        let mut dim = Tone::Card.rgba();
        dim[3] = VOICE_DIM * amount;
        c.panel("dim", "plate", PanelInstance::fill(plate, r, with_canvas_alpha(c, dim)), None);
        c.end_clip();
        c.layer();
    }

    // ---- the flow ----

    /// Opens the card on typing mode, the input focused (Super+Space tapped, or typing while
    /// it listened).
    pub fn open_typing(&mut self, text: &str) {
        self.open_orb();
        if self.card.top() != Panel::AgentAsk {
            self.card_push(Panel::AgentAsk);
        }
        self.card.ask.input = TextInput::default();
        self.card.ask.input.insert(text);
        self.card.ask.focused = true;
    }

    /// A printable key while listening switches to typing.
    pub fn type_while_listening(&mut self, text: &str) {
        self.cancel_listening();
        self.open_typing(text);
    }

    fn ask_submit(&mut self) {
        if self.card.ask.input.text.trim().is_empty() {
            return;
        }
        crate::sample::log(&format!("ask: {}", self.card.ask.input.text));
        self.card.ask.focused = false;
        self.card.ask.flow = Flow::Thinking(0.0);
        let said = self.card.ask.input.text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.agent.set_transcript(&said);
        self.agent.script_phase(AgentPhase::Thinking);
    }

    pub fn agent_input_key(&mut self, key: spatil_hud::widgets::InputKey) {
        use spatil_hud::widgets::InputOutcome;
        match self.card.ask.input.key(key) {
            InputOutcome::Submit => self.ask_submit(),
            InputOutcome::Cancel => self.card.ask.focused = false,
            _ => {}
        }
    }

    /// Steps the card's flow on `dt`: thinking turns into the plan, running steps every 1.5s
    /// in step with the rim's progress arc, and the finish hands over to the answer banner.
    /// True: it goes on by itself.
    pub(crate) fn tick_agent_flow(&mut self, dt_ms: f32) -> bool {
        match self.card.ask.flow {
            Flow::Thinking(ms) => {
                let ms = ms + dt_ms;
                if ms >= THINK_MS {
                    self.card.ask.flow = Flow::None;
                    self.agent.set_plan(&self.demo.plan.iter().map(|s| inline_text(s)).collect::<Vec<_>>());
                    self.show_plan();
                } else {
                    self.card.ask.flow = Flow::Thinking(ms);
                }
            }
            Flow::Running { step, ms } => {
                let total = self.demo.run.len();
                let ms = ms + dt_ms;
                if ms >= STEP_MS {
                    let step = step + 1;
                    if step >= total {
                        self.card.ask.flow = Flow::None;
                        self.agent.set_answer(crate::agent::mock::ANSWER);
                        // The banner takes it from here: Answering with Undo, then Done.
                        self.agent.resume(AgentPhase::Answering);
                        self.close_orb();
                    } else {
                        self.card.ask.flow = Flow::Running { step, ms: 0.0 };
                        self.script_run_step(step);
                    }
                } else {
                    self.card.ask.flow = Flow::Running { step, ms };
                }
            }
            Flow::None => {}
        }
        // The voice stand-in brings its plan while the card is open: the card shows it.
        if self.orb_expanded() && self.agent.phase() == AgentPhase::WaitingForYou {
            self.show_plan();
        }
        self.card.ask.flow != Flow::None
    }

    /// The plan one layer deeper; the orb rests while the card shows it.
    fn show_plan(&mut self) {
        if self.card.top() == Panel::AgentAsk {
            self.card.back();
        }
        if self.card.top() != Panel::AgentPlan {
            self.card_push(Panel::AgentPlan);
        }
        self.agent.script_phase(AgentPhase::Idle);
    }

    /// The rim counts the step under way (two thirds full at 2 of 3).
    pub fn script_run_step(&mut self, step: usize) {
        let total = self.demo.run.len() as u32;
        self.agent.script_phase(AgentPhase::Working { step: (step as u32 + 1).min(total), total });
    }

    pub fn agent_activate(&mut self, target: Target) {
        match target {
            Target::HeadAction => self.card_note("History"),
            Target::AskSuggestion(i) => {
                if let Some(s) = self.demo.suggestions.get(i) {
                    let text = s.text.clone();
                    self.card.ask.input = TextInput::default();
                    self.card.ask.input.insert(&text);
                    self.card.ask.focused = true;
                }
            }
            Target::AskField => self.card.ask.focused = true,
            Target::AskSend => self.ask_submit(),
            Target::PlanDoIt => {
                self.card_push(Panel::AgentRun);
                self.card.ask.flow = Flow::Running { step: 0, ms: 0.0 };
                self.script_run_step(0);
            }
            Target::PlanChange => {
                let request = self.demo.request.clone();
                self.agent.script_phase(AgentPhase::Idle);
                self.card.back();
                if self.card.top() != Panel::AgentAsk {
                    self.card_push(Panel::AgentAsk);
                }
                self.card.ask.input = TextInput::default();
                self.card.ask.input.insert(&request);
                self.card.ask.focused = true;
            }
            Target::RunStop => {
                crate::sample::log("stop the plan");
                self.card.ask.flow = Flow::None;
                self.agent.script_phase(AgentPhase::Idle);
                while self.card.back() {}
            }
            _ => {}
        }
    }
}

/// The plain text of a plan step, for the banner's plan lines.
pub fn inline_text(step: &[Inline]) -> String {
    step.iter()
        .map(|p| match p {
            Inline::Text(t) | Inline::Strong(t) | Inline::Tag(t) => t.as_str(),
        })
        .collect()
}

#[cfg(test)]
#[path = "../tests/panels/agent.rs"]
mod tests;
