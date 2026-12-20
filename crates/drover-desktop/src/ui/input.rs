//! Interactive focusable single-line and multiline text field helpers for GPUI views.

use gpui::prelude::*;
use gpui::{Div, SharedString, div, px};

use crate::model::theme::Palette;

use super::style::hsla;

pub(crate) use crate::model::controller::InputTarget;
pub(crate) use crate::model::keys::{apply_paste_text, apply_text_key};

/// Visual and interactive state of a text field box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldState {
    Idle,
    Focused,
    Disabled,
}

impl FieldState {
    /// Builds [`FieldState`] from `(focused, disabled)` booleans (`disabled` always takes precedence).
    #[must_use]
    pub(crate) const fn from_flags(focused: bool, disabled: bool) -> Self {
        if disabled {
            Self::Disabled
        } else if focused {
            Self::Focused
        } else {
            Self::Idle
        }
    }
}

/// Renders a styled text input box with active ring, cursor glyph, and placeholder.
#[must_use]
pub(crate) fn text_field_box(
    id: impl Into<SharedString>,
    value: &str,
    placeholder: &str,
    focused: bool,
    multiline: bool,
    masked: bool,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    text_field_box_with_state(
        id,
        value,
        placeholder,
        FieldState::from_flags(focused, false),
        multiline,
        masked,
        palette,
    )
}

/// Renders a styled text input box using an explicit [`FieldState`] (idle, focused, or disabled).
#[must_use]
pub(crate) fn text_field_box_with_state(
    id: impl Into<SharedString>,
    value: &str,
    placeholder: &str,
    state: FieldState,
    multiline: bool,
    masked: bool,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let active_focus = state == FieldState::Focused;
    let disabled = state == FieldState::Disabled;
    let border = if active_focus { palette.accent } else { palette.edge };
    let shown = if masked && !value.is_empty() {
        "•".repeat(value.chars().count().min(32))
    } else {
        value.to_owned()
    };
    let is_empty = shown.is_empty();
    let display = if is_empty && !active_focus {
        placeholder.to_owned()
    } else if active_focus {
        format!("{shown}│")
    } else {
        shown
    };
    let text_color = if disabled || (is_empty && !active_focus) {
        hsla(palette.mute)
    } else {
        hsla(palette.fg)
    };
    let mut field = div()
        .id(id.into())
        .w_full()
        .min_h(if multiline { px(84.0) } else { px(30.0) })
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(hsla(if disabled { palette.bg } else { palette.card }))
        .border_1()
        .border_color(hsla(border))
        .text_size(px(12.0))
        .text_color(text_color)
        .child(display);
    if !disabled {
        field = field.cursor_text();
    }
    field
}
