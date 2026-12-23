use crate::Tab;

#[allow(
    clippy::struct_excessive_bools,
    reason = "four orthogonal UI focus predicates match the Web keyAction context"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// Context passed into [`map_key`] describing the active modal/input state.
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
        if ctx.lightbox_open {
            return Some(KeyAction::CloseLightbox);
        }
        if ctx.sheet_open {
            return Some(KeyAction::CloseSheet);
        }
        return ctx.typing.then_some(KeyAction::BlurInput);
    }

    if ctx.typing || input.ctrl || input.alt || input.meta {
        return None;
    }

    if ctx.lightbox_open {
        return match input.key {
            "left" | "ArrowLeft" => Some(KeyAction::LightboxPrev),
            "right" | "ArrowRight" => Some(KeyAction::LightboxNext),
            _ => None,
        };
    }

    if ctx.sheet_open {
        return None;
    }

    match input.key {
        "1" => Some(KeyAction::SwitchTab(Tab::Queue)),
        "2" => Some(KeyAction::SwitchTab(Tab::Events)),
        "3" => Some(KeyAction::SwitchTab(Tab::Lanes)),
        "4" => Some(KeyAction::OpenJobs),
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
        if meta {
            if !buf.is_empty() {
                buf.clear();
                return true;
            }
            return false;
        }
        return buf.pop().is_some();
    }
    if key.eq_ignore_ascii_case("enter") && multiline && !meta && !ctrl {
        buf.push('\n');
        return true;
    }
    if !meta
        && !ctrl
        && let Some(ch) = key_char
        && !ch.is_empty()
        && ch.chars().all(|c| !c.is_control())
    {
        buf.push_str(ch);
        return true;
    }
    false
}

/// Appends clipboard text into an active text field, normalizing line endings for multiline fields and stripping outer newlines / control characters for single-line fields (such as bearer tokens).
pub fn apply_paste_text(buf: &mut String, text: &str, multiline: bool) -> bool {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = if multiline {
        normalized
            .chars()
            .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
            .collect()
    } else {
        normalized
            .trim_matches('\n')
            .chars()
            .filter_map(|c| {
                if c == '\n' {
                    Some(' ')
                } else if !c.is_control() {
                    Some(c)
                } else {
                    None
                }
            })
            .collect()
    };
    if cleaned.is_empty() {
        return false;
    }
    buf.push_str(&cleaned);
    true
}

#[cfg(kani)]
#[path = "keys_kani.rs"]
mod kani_proofs;
