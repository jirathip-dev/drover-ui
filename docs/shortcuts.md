# Keyboard shortcuts

Shortcuts work when no text field has focus and no modifier key (`Ctrl`, `Alt`, `Cmd`) is held.

| Key | Does |
|---|---|
| `1` | The `queue` tab |
| `2` | The `events` tab |
| `3` | The `lanes` tab |
| `4` | The Ops tab |
| `/` | Focus the filter |
| `Esc` | Close the open sheet; in a text field, leave it |
| `←` `→`, `Esc` | In a mockup image lightbox: the previous or next image, close |
| `Enter` | In the blockers field of an issue sheet: save |

See `register_shortcuts` in `crates/drover-web/src/web/mod.rs` and the interaction checks in `scripts/browser.mjs`.
