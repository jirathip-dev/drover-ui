# drover-ui rules

- Zero Blocks SDUI, zero `/desk`, zero `threads` tab — keep the authentic terminal board (enforced by: local/ui-checks).
- Keep `dist/app.js` and `web/src/app.js` byte-identical (enforced by: local/ui-checks).
- Escape every API string rendered into HTML with `esc(...)`; forbid `eval`, `new Function`, and inline `on*=` attributes (enforced by: local/ui-checks).
- Validate every colour scheme JSON and sprite pack SVG on every change (enforced by: local/ui-checks).
