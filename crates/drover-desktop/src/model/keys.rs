//! Keyboard shortcut state machine matching `docs/shortcuts.md` and `web/src/app.js` `keyAction`.

use crate::model::config::Tab;

/// Context passed into [`map_key`] describing the active modal/input state.
#[allow(
    clippy::struct_excessive_bools,
    reason = "four orthogonal UI focus predicates match the Web keyAction context"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct KeyContext {
    pub typing: bool,
    pub lightbox_open: bool,
    pub sheet_open: bool,
    pub scene_open: bool,
}

/// Normalized keyboard event input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyInput<'a> {
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// High-level action produced by a shortcut keystroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    SwitchTab(Tab),
    ToggleScene,
    FocusFilter,
    Refresh,
    BlurInput,
    CloseSheet,
    CloseLightbox,
    LightboxPrev,
    LightboxNext,
    ScenePrevRepo,
    SceneNextRepo,
}

/// Maps one key press to a [`KeyAction`], mirroring `docs/shortcuts.md`.
#[must_use]
pub(crate) fn map_key(input: KeyInput<'_>, ctx: KeyContext) -> Option<KeyAction> {
    if input.key.eq_ignore_ascii_case("escape") {
        if ctx.typing {
            return Some(KeyAction::BlurInput);
        }
        if ctx.lightbox_open {
            return Some(KeyAction::CloseLightbox);
        }
        if ctx.sheet_open {
            return Some(KeyAction::CloseSheet);
        }
        return None;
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

    if ctx.scene_open {
        match input.key {
            "left" | "ArrowLeft" => return Some(KeyAction::ScenePrevRepo),
            "right" | "ArrowRight" => return Some(KeyAction::SceneNextRepo),
            _ => {}
        }
    }

    match input.key {
        "1" => Some(KeyAction::SwitchTab(Tab::Queue)),
        "2" => Some(KeyAction::SwitchTab(Tab::Events)),
        "3" => Some(KeyAction::SwitchTab(Tab::Lanes)),
        "4" => Some(KeyAction::SwitchTab(Tab::Jobs)),
        "s" | "S" => Some(KeyAction::ToggleScene),
        "/" => Some(KeyAction::FocusFilter),
        "r" | "R" => Some(KeyAction::Refresh),
        _ => None,
    }
}

/// Applies one keystroke edit (`text` append, backspace, clear, newline) to a string buffer.
pub(crate) fn apply_text_key(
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

/// Appends clipboard text into an active text field, normalizing line endings for multiline fields
/// and stripping outer newlines / control characters for single-line fields (such as bearer tokens).
pub(crate) fn apply_paste_text(buf: &mut String, text: &str, multiline: bool) -> bool {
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
mod kani_proofs {
    use super::*;

    const KEYS: [&str; 16] = [
        "escape",
        "Escape",
        "1",
        "2",
        "3",
        "4",
        "s",
        "S",
        "/",
        "r",
        "R",
        "left",
        "ArrowLeft",
        "right",
        "ArrowRight",
        "x",
    ];

    #[kani::proof]
    #[kani::unwind(12)]
    fn verify_keymap_modal_isolation_and_escape_priority() {
        let key_idx: usize = kani::any();
        kani::assume(key_idx < KEYS.len());
        let input = KeyInput {
            key: KEYS[key_idx],
            ctrl: kani::any(),
            alt: kani::any(),
            meta: kani::any(),
        };
        let ctx = KeyContext {
            typing: kani::any(),
            lightbox_open: kani::any(),
            sheet_open: kani::any(),
            scene_open: kani::any(),
        };

        let action = map_key(input, ctx);
        let is_escape = key_idx < 2;
        if is_escape {
            let expected = if ctx.typing {
                Some(KeyAction::BlurInput)
            } else if ctx.lightbox_open {
                Some(KeyAction::CloseLightbox)
            } else if ctx.sheet_open {
                Some(KeyAction::CloseSheet)
            } else {
                None
            };
            assert_eq!(action, expected);
            return;
        }

        if ctx.typing || input.ctrl || input.alt || input.meta {
            assert_eq!(action, None);
            return;
        }
        if ctx.lightbox_open {
            assert!(matches!(
                action,
                None | Some(KeyAction::LightboxPrev | KeyAction::LightboxNext)
            ));
            return;
        }
        if ctx.sheet_open {
            assert_eq!(action, None);
        }
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn verify_apply_text_key_rejects_control_chars_and_respects_modifiers() {
        let mut buf = String::with_capacity(4);
        let non_empty: bool = kani::any();
        if non_empty {
            buf.push('a');
        }
        let meta: bool = kani::any();
        let ctrl: bool = kani::any();
        let multiline: bool = kani::any();
        let key_choice: u8 = kani::any();
        kani::assume(key_choice < 4);

        match key_choice {
            0 => {
                let changed = apply_text_key(&mut buf, "backspace", None, meta, ctrl, multiline);
                assert_eq!(changed, non_empty);
                assert!(buf.is_empty());
            }
            1 => {
                let changed = apply_text_key(&mut buf, "enter", None, meta, ctrl, multiline);
                assert_eq!(changed, multiline && !meta && !ctrl);
                if changed {
                    assert!(buf.ends_with('\n'));
                }
            }
            2 => {
                // Control character must never be inserted regardless of modifiers.
                let changed = apply_text_key(&mut buf, "x", Some("\u{0007}"), meta, ctrl, multiline);
                assert!(!changed);
            }
            _ => {
                let changed = apply_text_key(&mut buf, "x", Some("x"), meta, ctrl, multiline);
                assert_eq!(changed, !meta && !ctrl);
            }
        }
    }
}
