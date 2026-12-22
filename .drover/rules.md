# drover-ui rules

- Zero Blocks SDUI, zero `/desk`, zero `threads` tab — keep native controls and System, Light and Dark appearance (enforced by: local/ui-checks).
- Keep `dist/app.js` and `web/src/app.js` byte-identical (enforced by: local/ui-checks).
- Escape every API string rendered into HTML with `esc(...)`; forbid `eval`, `new Function`, and inline `on*=` attributes (enforced by: local/ui-checks).
- Validate both Clean palettes and exclude retired scene assets from the shipped board (enforced by: local/ui-checks).
- **Multi-surface parity**: Every user-facing feature, UI change, or API field — unless the issue is explicitly scoped to one surface (`web:`, `desktop:`, `ios:`) — MUST update all present surfaces in the same PR: Web (`web/` + `dist/`), shared Rust core + FFI (`crates/drover-client` + `crates/drover-ffi`), macOS GPUI desktop (`crates/drover-desktop`), and thin SwiftUI iOS/iPad shell (`apple/`) (enforced by: local/ui-checks for the Queue summary and Event filters, PR review for other behavior).
- **Rust core single source of truth**: Keep API, SSE, models, caching, and formatters in `crates/drover-client` — never duplicate business logic in GPUI views (`crates/drover-desktop`) or SwiftUI (`apple/`) (enforced by: none).
- **GPUI 0.3.0 launch rule**: Never wrap `cx.open_window(...)` in `drop(...)`; always call `.detach_and_log_err(cx)`, call `cx.activate(true)`, and register `on_window_closed` quit handling (`if cx.windows().is_empty() { cx.quit(); }`) (enforced by: none).

- Keep Rust, TypeScript and TSX source and tests free of comments except a single line of public API documentation, `// SAFETY:` directly above unsafe code and issue-linked `// TODO(#N)` notes (enforced by: core/arch). See [public API contracts](../docs/public-contracts.md) for field and error semantics.
