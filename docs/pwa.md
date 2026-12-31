# Install as an app (PWA)

The board ships a web app manifest (`dist/manifest.webmanifest`) and icons, so a browser can install it as an app
with its own icon and window.

- **iPhone and iPad (Safari):** open the board, tap Share, then **Add to Home Screen**.
- **Android (Chrome):** open the board, open the menu, then **Install app** (or **Add to Home screen**).
- **Desktop (Chrome, Edge):** the install icon in the address bar, or the menu's **Install drover**.

Browsers install a PWA only from a secure origin: `http://127.0.0.1` or `localhost`, or HTTPS. To use the board on a
phone, serve drover over HTTPS on a private network you control, for example a tailnet name such as
`https://host-a.tailnet.example`; never expose it publicly ([SECURITY.md](../SECURITY.md)).

The tab icon follows the system's light or dark appearance. An installed board keeps the light icon, because browsers
cannot switch it.

An installed board updates itself like a tab does: when a newer build is served it reloads
([releases.md](releases.md)).

## Push alerts

Where the browser supports Web Push (on iOS, only in an installed PWA), `⚙` shows **push alerts**. Turning them on
subscribes this device to drover's alerts, such as an owner ask or a lane that needs recovery. drover serves the
service worker (`/sw.js`) and the VAPID key; the board only subscribes and unsubscribes (`crates/drover-web/src/web/alerts/mod.rs`).
