# Keyboard shortcuts

Shortcuts work when no text field has focus and no modifier key (`Ctrl`, `Alt`, `Cmd`) is held.

| Key | Does |
|---|---|
| `1` | The `fleet` tab |
| `2` | The `queue` tab |
| `3` | The `events` tab |
| `4` | The `lanes` tab |
| `5` | Open Jobs from Queue |
| `/` | Focus the filter. On Fleet, open Queue first |
| `Esc` | Close the top sheet or lightbox. Confirm before discarding a draft |
| `←` `→`, `Esc` | In a mockup image lightbox: the previous or next image, close |
| `Enter` | In the blockers field of an issue sheet: save |

In the Mac menu bar panel:

| Key | Does |
|---|---|
| `Tab`, `↓` | The next control |
| `Shift` + `Tab`, `↑` | The previous control |
| `Enter`, `Space` | Use the control |
| `Esc` | Close the "..." menu, then the panel |

See `register_shortcuts` in `crates/drover-web/src/web/shell/mod.rs` and the interaction checks in `scripts/browser/tour.mjs`.
