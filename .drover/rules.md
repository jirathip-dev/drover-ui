# drover-ui rules

- Zero Blocks SDUI, zero `/desk`, zero `threads` tab — keep native controls and System, Light and Dark appearance (enforced by: local/ui-checks).
- Rebuild `dist/` with `scripts/build-web.sh` after changing compiled sources. Ship only generated JS glue and the Leptos WASM board (enforced by: local/ui-checks).
- Render API strings as text nodes and reject raw HTML injection; forbid `eval`, `new Function`, and inline `on*=` attributes (enforced by: local/ui-checks).
- Validate the Light and Dark roles in `design/ui.json` and exclude retired scene assets from the shipped board (enforced by: local/ui-checks).
- **Multi-surface parity**: Every user-facing feature, UI change, or API field — unless the issue is explicitly scoped to one surface (`web:`, `desktop:`, `ios:`) — MUST update all present surfaces in the same PR: Web (`crates/drover-web` + `dist/`), shared Rust core + FFI (`crates/drover-client` + `crates/drover-ffi`), macOS GPUI desktop (`crates/drover-desktop`), and thin SwiftUI iOS/iPad shell (`apple/`) (enforced by: local/ui-checks for compiled WASM, tokens, Queue and Event cases, PR review for other behavior).
- **Rust core single source of truth**: Keep API, SSE, models, caching, and formatters in `crates/drover-client` — never duplicate business logic in GPUI views (`crates/drover-desktop`) or SwiftUI (`apple/`) (enforced by: none).
- **GPUI 0.3.0 launch rule**: Never wrap `cx.open_window(...)` in `drop(...)`; always call `.detach_and_log_err(cx)`, call `cx.activate(true)`, and register `on_window_closed` quit handling (`if cx.windows().is_empty() { cx.quit(); }`) (enforced by: none).

- Keep Rust, TypeScript and TSX source and tests free of comments except a single line of public API documentation, `// SAFETY:` directly above unsafe code and issue-linked `// TODO(#N)` notes (enforced by: core/arch). See [public API contracts](../docs/public-contracts.md) for field and error semantics.
