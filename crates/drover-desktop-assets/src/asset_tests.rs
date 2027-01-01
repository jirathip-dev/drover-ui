use crate::Tab;
use crate::keys::{KeyAction, KeyContext, KeyInput, apply_paste_text, apply_text_key, map_key};
use crate::theme::{RgbaColor, SchemeId};

const BOARD: KeyContext = KeyContext {
    typing: false,
    lightbox_open: false,
    sheet_open: false,
};
const TYPING: KeyContext = KeyContext { typing: true, ..BOARD };
const LIGHTBOX: KeyContext = KeyContext {
    lightbox_open: true,
    ..BOARD
};
const SHEET: KeyContext = KeyContext {
    sheet_open: true,
    ..BOARD
};
const SHORTCUTS: [(&str, KeyAction); 8] = [
    ("1", KeyAction::SwitchTab(Tab::Fleet)),
    ("2", KeyAction::SwitchTab(Tab::Queue)),
    ("3", KeyAction::SwitchTab(Tab::Events)),
    ("4", KeyAction::SwitchTab(Tab::Lanes)),
    ("5", KeyAction::OpenJobs),
    ("/", KeyAction::FocusFilter),
    ("r", KeyAction::Refresh),
    ("R", KeyAction::Refresh),
];

fn press(key: &str) -> KeyInput<'_> {
    KeyInput {
        key,
        ctrl: false,
        alt: false,
        meta: false,
    }
}

#[test]
fn a_tab_has_its_own_label_and_title() {
    let names = [Tab::Fleet, Tab::Queue, Tab::Events, Tab::Lanes].map(|tab| (tab.label(), tab.title()));
    assert_eq!(
        names,
        [
            ("fleet", "Fleet"),
            ("queue", "Queue"),
            ("events", "Events"),
            ("lanes", "Lanes")
        ]
    );
}

#[test]
fn a_shortcut_works_only_on_the_plain_board() {
    for (key, action) in SHORTCUTS {
        assert_eq!(map_key(press(key), BOARD), Some(action), "{key}");
        for busy in [TYPING, LIGHTBOX, SHEET] {
            assert_eq!(map_key(press(key), busy), None, "{key} {busy:?}");
        }
        for held in [
            KeyInput {
                ctrl: true,
                ..press(key)
            },
            KeyInput {
                alt: true,
                ..press(key)
            },
            KeyInput {
                meta: true,
                ..press(key)
            },
        ] {
            assert_eq!(map_key(held, BOARD), None, "{held:?}");
        }
    }
    assert_eq!(map_key(press("s"), BOARD), None);
}

#[test]
fn arrows_and_escape_act_on_what_is_open() {
    for (keys, action) in [
        (["left", "ArrowLeft"], KeyAction::LightboxPrev),
        (["right", "ArrowRight"], KeyAction::LightboxNext),
    ] {
        for key in keys {
            assert_eq!(map_key(press(key), LIGHTBOX), Some(action), "{key}");
            assert_eq!(map_key(press(key), BOARD), None, "{key}");
        }
    }
    let both = KeyContext {
        lightbox_open: true,
        ..SHEET
    };
    for (open, action) in [
        (both, Some(KeyAction::CloseLightbox)),
        (SHEET, Some(KeyAction::CloseSheet)),
        (TYPING, Some(KeyAction::BlurInput)),
        (BOARD, None),
    ] {
        assert_eq!(map_key(press("Escape"), open), action, "{open:?}");
    }
}

#[test]
fn typing_changes_the_text_only_with_plain_keys() {
    let typed = |key: &str, text: Option<&str>, [meta, ctrl, multiline]: [bool; 3]| {
        let mut buf = "ab".to_owned();
        let changed = apply_text_key(&mut buf, key, text, meta, ctrl, multiline);
        (changed, buf)
    };
    let same = (false, "ab".to_owned());
    let plain = [false; 3];
    assert_eq!(typed("c", Some("c"), plain), (true, "abc".to_owned()));
    assert_eq!(typed("Backspace", None, plain), (true, "a".to_owned()));
    assert_eq!(typed("backspace", None, [true, false, false]), (true, String::new()));
    assert_eq!(typed("enter", None, [false, false, true]), (true, "ab\n".to_owned()));
    for (key, text, held) in [
        ("enter", None, plain),
        ("c", Some("c"), [true, false, false]),
        ("c", Some("c"), [false, true, false]),
        ("c", Some("c"), [true, true, false]),
        ("f1", Some(""), plain),
        ("tab", Some("\t"), plain),
        ("c", None, [false, false, true]),
    ] {
        assert_eq!(typed(key, text, held), same, "{key} {held:?}");
    }
    assert!(!apply_text_key(
        &mut String::new(),
        "backspace",
        None,
        false,
        false,
        false
    ));
}

#[test]
fn pasted_text_loses_what_the_field_cannot_hold() {
    let pasted = |text: &str, multiline: bool| {
        let mut buf = "a".to_owned();
        let changed = apply_paste_text(&mut buf, text, multiline);
        (changed, buf)
    };
    let text = "\r\nb\tc\u{7}\rd\n";
    assert_eq!(pasted(text, true), (true, "a\nb\tc\nd\n".to_owned()));
    assert_eq!(pasted(text, false), (true, "abc d".to_owned()));
    assert_eq!(pasted("\n\u{7}", false), (false, "a".to_owned()));
}

#[test]
fn a_color_keeps_each_channel_in_its_place() {
    let color = RgbaColor::rgba(0x0012_3456, 0x78);
    assert_eq!(color.rgb_channels(), (0x12, 0x34, 0x56));
    assert_eq!(color.packed_rgba(), 0x1234_5678);
    assert_eq!(color.with_alpha(0x9a).packed_rgba(), 0x1234_569a);
    assert_eq!(RgbaColor::rgb(0x0012_3456).packed_rgba(), 0x1234_56ff);
}

#[test]
fn a_scheme_names_and_shows_its_own_palette() {
    let shown = SchemeId::ALL.map(|scheme| (scheme.id(), scheme.label(), scheme.palette().dark));
    assert_eq!(
        shown,
        [
            ("system", "System", true),
            ("clean-light", "Light", false),
            ("clean-dark", "Dark", true)
        ]
    );
}
