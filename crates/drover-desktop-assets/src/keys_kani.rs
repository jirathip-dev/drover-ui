use super::*;

const KEYS: [&str; 17] = [
    "escape",
    "Escape",
    "1",
    "2",
    "3",
    "4",
    "5",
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
    };

    let action = map_key(input, ctx);
    let is_escape = key_idx < 2;
    if is_escape {
        let expected = if ctx.lightbox_open {
            Some(KeyAction::CloseLightbox)
        } else if ctx.sheet_open {
            Some(KeyAction::CloseSheet)
        } else if ctx.typing {
            Some(KeyAction::BlurInput)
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
            let changed = apply_text_key(&mut buf, "x", Some("\u{0007}"), meta, ctrl, multiline);
            assert!(!changed);
        }
        _ => {
            let changed = apply_text_key(&mut buf, "x", Some("x"), meta, ctrl, multiline);
            assert_eq!(changed, !meta && !ctrl);
        }
    }
}
