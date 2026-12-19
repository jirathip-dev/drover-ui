// UI build auto-reload (parity with v1 web/src/main.ts `upgrade()`): spot a newer drover-ui build and reload,
// deferring while the user is typing. Pure logic with injected effects so scripts/ui.test.mjs can drive it in node.
//
// Signals, per source, each compared to the first value that source reported:
//   'x-build'   response header on /api/v1/* (when drover sends one)
//   'ui_build'  field in /api/v1/status (when drover sends one)
//   'probe'     fingerprint of the served UI files: their etag, or else an FNV-1a hash of the body

export const PROBE_PATHS = ['/', '/app.js', '/scene.js', '/board.css', '/build.js', '/push.js'];
export const MAX_RELOADS = 3;

/** FNV-1a 32-bit hash of `text`, as 8 hex digits. */
export function fnv1a(text) {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

/** One fingerprint for the served UI files, or null when any of them could not be read. */
export async function probeFingerprint(fetchFn, paths = PROBE_PATHS) {
  const parts = await Promise.all(paths.map(async (p) => {
    const r = await fetchFn(p, { cache: 'no-store' });
    if (!r.ok) return null;
    const tag = r.headers.get('etag');
    return tag ? `e${tag}` : `h${fnv1a(await r.text())}`;
  }));
  return parts.includes(null) ? null : parts.join('.');
}

/**
 * `seen(source, build)` records a build id; once a source reports an id different from its first one, the page
 * reloads. While typing it calls `onDefer` once and retries on the next focusout. At most `maxReloads` reloads per
 * build id per session, so a server that never settles cannot loop the page.
 */
export function createBuildWatcher({ reload, isTyping, onDefer = () => {}, onFocusOut, storage, maxReloads = MAX_RELOADS }) {
  const base = new Map();
  let leaving = false;
  const upgrade = (b) => {
    if (isTyping()) {
      onFocusOut(() => upgrade(b));
      return 'deferred';
    }
    const k = `drover.reloads:${b}`;
    const n = Number(storage.getItem(k) ?? 0);
    if (n >= maxReloads) return 'capped';
    storage.setItem(k, String(n + 1));
    reload();
    return 'reloaded';
  };
  return {
    seen(source, build) {
      if (typeof build !== 'string' || !build) return false;
      if (!base.has(source)) {
        base.set(source, build);
        return false;
      }
      if (base.get(source) === build) return false;
      if (!leaving) {
        leaving = true;
        if (upgrade(build) === 'deferred') onDefer(build);
      }
      return true;
    },
    has(source) {
      return base.has(source);
    },
  };
}
