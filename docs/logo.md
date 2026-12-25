# Drover identity

The logo is a quiet slate horse facing forward, with a pale nose and dark eyes with a white shine.
`assets/logo/drover-light.svg` and `assets/logo/drover-dark.svg` are the approved drawings. Do not edit them by hand.

`assets/logo/drover-menubar.svg` is the one-colour version for the macOS menu bar. AppKit tints it as a template image,
and it leaves out the forelock line and neck so that it stays clear at 18 px.

| Where | Icon |
|---|---|
| iPhone and iPad | Settings, App icon: Match iPhone (default), Light or Dark. iOS keeps the choice. |
| `Drover.app` in the Dock and Finder | Follows the system on macOS 26 and later, light on older versions. No setting. |
| Browser tab | Follows the system. No setting. |
| Installed web app | Light, because browsers cannot switch it. No setting. |

After changing a drawing, run `node scripts/icons.mjs` to redraw every PNG in `dist/` and the Apple asset catalog. Set
`PLAYWRIGHT_CORE` to an installed Playwright package if needed. Pass a private directory to also get pictures at 1024,
180, 60, 32 and 16 px on light and dark backgrounds. The Mac icon is built from the same PNGs by
`scripts/macos-app-icon.sh`.

Use the mark for the launcher, window identity and documentation. The in-app
header starts with the current view or navigation. Functional icons use the
current foreground or semantic colour and have an accessible name when alone.
