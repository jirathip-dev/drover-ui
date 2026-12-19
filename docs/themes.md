# Theme packs and colour schemes

The look has two independent parts, both picked in `⚙` (settings) and remembered per browser:

- a **theme pack**: the sprites, words and Scene backdrop;
- a **colour scheme**: the palette.

## Theme packs

| Pack | Lanes are… | Scene |
|---|---|---|
| `farm` (default) | horses: grazing, on the trail, in the stable, at the gate | drawn in code: clouds, hills, grass |
| `bush` | roos: having a kip, on the move | `scene.svg` backdrop, outdoors |
| `garden` | plants: resting, being tended | `scene.svg` backdrop, indoors |
| `kitchen` | chefs: standing by, on the line | `scene.svg` backdrop, indoors |
| `terminal` | plain glyphs, no sprites | none |

A pack is a folder in `dist/packs/<pack>/`:

- `theme.json`: which sprite each lane state uses (`poses`), status glyphs, the words for states and things
  (`words`, so `idle` reads as "grazing" on the farm), Scene settings (`scene`, `load_scene`, `moments`) and ASCII
  fallbacks.
- `sprites.svg`: one `<symbol>`-style group per sprite id, inlined into the page so CSS can animate it.
- `scene.svg` (optional): the Scene mode backdrop.
- `icon-180.png`, `icon-192.png`, `icon-512.png` (optional): the pack's own icons.

To add a pack, add the folder, add its name to `PACKS` in `web/src/app.js` (and copy to `dist/`), and run
`node scripts/check-ui.mjs`, which validates every pack's JSON and SVG.

## Colour schemes

16 schemes ship in `dist/schemes/`: a clean dark and light pair, a dark and light pair per pack, and GitHub dark,
Dracula, Gruvbox, Nord, Solarized dark and Paper. A scheme is JSON mapping CSS custom properties to colours:

```json
{"label": "Nord", "color-scheme": "dark", "tokens": {"--bg": "#2e3440", "--fg": "#e5e9f0", "--g": "#9ccc8c"}}
```

A file may hold a `schemes.dark` and `schemes.light` pair instead (`clean.json`). To add one, drop the JSON in
`dist/schemes/`, list it in `SCHEMES` in `web/src/app.js` (and `dist/app.js`), and run the checks.
