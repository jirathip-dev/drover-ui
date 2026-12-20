# Keyboard shortcuts

Shortcuts work when no text field has focus and no modifier key (`Ctrl`, `Alt`, `Cmd`) is held.

| Key | Does |
|---|---|
| `1` | The `queue` tab |
| `2` | The `events` tab |
| `3` | The `lanes` tab |
| `4` | The `jobs` tab |
| `s` | Scene mode on or off |
| `/` | Focus the filter |
| `Esc` | Close the open sheet; in a text field, leave it |
| `←` `→` | In Scene mode: the previous or next repo |
| `←` `→`, `Esc` | In a mockup image lightbox: the previous or next image, close |
| `Enter` | In the blockers field of an issue sheet: save |

The key map is `keyAction` in `web/src/app.js`, covered by `scripts/ui.test.mjs`.
