# Keyboard shortcuts

Shortcuts work when no text field has focus and no modifier key (`Ctrl`, `Alt`, `Cmd`) is held.

| Key | Does |
|---|---|
| `1` | The `queue` tab |
| `2` | The `events` tab |
| `3` | The `lanes` tab |
| `4` | Open Jobs from Queue |
| `/` | Focus the filter |
| `Esc` | Close the top sheet or lightbox. Confirm before discarding a draft |
| `←` `→`, `Esc` | In a mockup image lightbox: the previous or next image, close |
| `Enter` | In the blockers field of an issue sheet: save |

See `register_shortcuts` in `crates/drover-web/src/web/mod.rs` and the interaction checks in `scripts/browser.mjs`.
