//! Every size that two drawings or more share, by what it is for, in the shell's own units.

/// How large words are.
pub mod text {
    /// The title of a card that asks you something.
    pub const CARD_TITLE: f32 = 18.0;
    /// The title of a panel.
    pub const TITLE: f32 = 15.0;
    /// What a card that asks says, and its buttons.
    pub const CARD: f32 = 14.0;
    /// The quiet line on such a card.
    pub const CARD_QUIET: f32 = 13.5;
    /// A name or a title in a panel.
    pub const NORMAL: f32 = 13.0;
    /// Words in a tighter row, and on a banner's buttons.
    pub const ROW: f32 = 12.5;
    /// A button in a panel, and text that goes on for more than a line.
    pub const SMALL: f32 = 12.0;
    /// The quiet line under a name.
    pub const DETAIL: f32 = 11.5;
    /// Small headings, times and remarks.
    pub const LABEL: f32 = 11.0;
}

/// How round corners are.
pub mod corner {
    /// The card itself, and what stands on its own as it does.
    pub const CARD: f32 = 22.0;
    /// A line or two that stand alone: on a frozen app, and where a question for a password isn't shown.
    pub const NOTE: f32 = 16.0;
    /// A group, a tile, an alert, or a card to choose.
    pub const PLATE: f32 = 14.0;
    /// A row, and a list on a card that asks.
    pub const ROW: f32 = 12.0;
    /// A button in a panel, and the chip an app's icon stands on.
    pub const BUTTON: f32 = 9.0;
    /// A single button in a banner.
    pub const BANNER_BUTTON: f32 = 10.0;
    /// The buttons under a plan.
    pub const PLAN_BUTTON: f32 = 11.0;
    /// The buttons at the foot of the control centre.
    pub const FOOT_BUTTON: f32 = 11.0;
    /// A button or a field on a card that asks, and the one button a panel is for.
    pub const CARD_BUTTON: f32 = 12.0;
    /// The edge round a button that is only words.
    pub const WORDS: f32 = 8.0;
    /// A key's cap.
    pub const CAP: f32 = 6.0;
}

/// How tall things are.
pub mod height {
    pub const BUTTON: f32 = 30.0;
    /// The buttons of a question inside a panel.
    pub const ANSWER: f32 = 32.0;
    /// A button in a banner, and on a frozen app's line.
    pub const BANNER_BUTTON: f32 = 36.0;
    /// A button on a card that asks, and a panel's large ones.
    pub const CARD_BUTTON: f32 = 40.0;
    /// A button that is only words.
    pub const WORDS: f32 = 28.0;
    pub const ROW: f32 = 42.0;
    /// A row with more room, as in Session.
    pub const TALL_ROW: f32 = 44.0;
    /// A row on a card that asks.
    pub const CARD_ROW: f32 = 38.0;
}

/// How far things stay from the side of what they are in.
pub mod pad {
    /// A plate, from the side of the card.
    pub const CARD: f32 = 16.0;
    /// A small heading, from the side of the card.
    pub const LABEL: f32 = 18.0;
    /// What is on a plate, from its side.
    pub const INSIDE: f32 = 12.0;
    /// Over the first part of a panel, and under its last.
    pub const PANEL: f32 = 12.0;
    /// What is on a card that asks, from its side.
    pub const ASKS: f32 = 24.0;
    /// A card, from the edge of a small screen.
    pub const EDGE: f32 = 12.0;
    /// The words on a button.
    pub const BUTTON: f32 = 14.0;
    /// The words on a button of a card that asks.
    pub const CARD_BUTTON: f32 = 18.0;
}

/// What is left free between two of a kind.
pub mod gap {
    pub const BUTTONS: f32 = 8.0;
    /// On a card that asks.
    pub const CARD_BUTTONS: f32 = 10.0;
}

pub mod width {
    /// A plate in the control centre: its card without the sides.
    pub const PLATE: f32 = 348.0;
}

/// How thick a line between two rows is.
pub const LINE: f32 = 1.0;
