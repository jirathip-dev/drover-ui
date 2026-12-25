use crate::Tab;

/// Context passed into [`map_key`] describing the active modal/input state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyContext {
    pub typing: bool,
    pub lightbox_open: bool,
    pub sheet_open: bool,
}

/// Normalized keyboard event input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInput<'a> {
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// High-level action produced by a shortcut keystroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    SwitchTab(Tab),
    OpenJobs,
    FocusFilter,
    Refresh,
    BlurInput,
    CloseSheet,
    CloseLightbox,
    LightboxPrev,
    LightboxNext,
}

/// Maps one key press to a [`KeyAction`], mirroring `docs/shortcuts.md`.
#[must_use]
pub fn map_key(input: KeyInput<'_>, ctx: KeyContext) -> Option<KeyAction> {
    if input.key.eq_ignore_ascii_case("escape") {
        return if ctx.lightbox_open {
            Some(KeyAction::CloseLightbox)
        } else if ctx.sheet_open {
            Some(KeyAction::CloseSheet)
        } else {
            ctx.typing.then_some(KeyAction::BlurInput)
        };
    }

    if ctx.typing || input.ctrl || input.alt || input.meta {
        return None;
    }

    match input.key {
        "left" | "ArrowLeft" if ctx.lightbox_open => Some(KeyAction::LightboxPrev),
        "right" | "ArrowRight" if ctx.lightbox_open => Some(KeyAction::LightboxNext),
        _ if ctx.lightbox_open || ctx.sheet_open => None,
        "1" => Some(KeyAction::SwitchTab(Tab::Fleet)),
        "2" => Some(KeyAction::SwitchTab(Tab::Queue)),
        "3" => Some(KeyAction::SwitchTab(Tab::Events)),
        "4" => Some(KeyAction::SwitchTab(Tab::Lanes)),
        "5" => Some(KeyAction::OpenJobs),
        "/" => Some(KeyAction::FocusFilter),
        "r" | "R" => Some(KeyAction::Refresh),
        _ => None,
    }
}

/// Applies one keystroke edit (`text` append, backspace, clear, newline) to a string buffer.
pub fn apply_text_key(
    buf: &mut String,
    key: &str,
    key_char: Option<&str>,
    meta: bool,
    ctrl: bool,
    multiline: bool,
) -> bool {
    if key.eq_ignore_ascii_case("backspace") {
        let before = buf.len();
        if meta {
            buf.clear();
        } else {
            buf.pop();
        }
        return buf.len() != before;
    }
    let typed = if key.eq_ignore_ascii_case("enter") && multiline {
        Some("\n")
    } else {
        key_char.filter(|text| !text.is_empty() && !text.contains(char::is_control))
    };
    match typed {
        Some(text) if !meta && !ctrl => buf.push_str(text),
        _ => return false,
    }
    true
}

/// Appends clipboard text into an active text field, normalizing line endings for multiline fields and stripping outer newlines / control characters for single-line fields (such as bearer tokens).
pub fn apply_paste_text(buf: &mut String, text: &str, multiline: bool) -> bool {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned = if multiline {
        normalized.replace(|c: char| c.is_control() && c != '\n' && c != '\t', "")
    } else {
        normalized
            .trim_matches('\n')
            .replace('\n', " ")
            .replace(char::is_control, "")
    };
    buf.push_str(&cleaned);
    !cleaned.is_empty()
}

#[cfg(kani)]
#[path = "keys_kani.rs"]
mod kani_proofs;
