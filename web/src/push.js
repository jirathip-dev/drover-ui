// Web Push alerts opt-in (drover#10): owner asks and rate-limit/recovery escalations as phone notifications.
// Pure logic with injected effects (`nav` = navigator, `api` = app.js api()) so scripts/ui.test.mjs can drive it.
// drover serves a push-only /sw.js; a dist/sw.js would replace it and must handle `push` and `notificationclick`.

export const SW_URL = '/sw.js';
export const PUSH_TIMEOUT_MS = 6000;

/** Race an async push step against a timeout; aborts an AbortController if supported. */
export function withTimeout(fn, ms = PUSH_TIMEOUT_MS, label = 'push request timed out', timers = {}) {
  const setT = timers.setTimeout || globalThis.setTimeout;
  const clearT = timers.clearTimeout || globalThis.clearTimeout;
  const ac = typeof AbortController === 'function' ? new AbortController() : null;
  let work;
  try {
    work = Promise.resolve(typeof fn === 'function' ? fn(ac ? ac.signal : undefined) : fn);
  } catch (e) {
    work = Promise.reject(e);
  }
  if (!(ms > 0)) return work;
  work.catch(() => {});
  let timer;
  const limit = new Promise((_, reject) => {
    timer = setT(() => {
      if (ac) ac.abort();
      reject(new Error(label));
    }, ms);
  });
  return Promise.race([work, limit]).finally(() => clearT(timer));
}

/** Web Push needs a service worker and PushManager (missing on iOS Safari outside an installed PWA). */
export function pushSupported(win) {
  return !!(win && win.navigator && win.navigator.serviceWorker && win.PushManager);
}

/** Base64url VAPID public key -> Uint8Array for pushManager.subscribe's applicationServerKey. */
export function b64urlToBytes(s) {
  const b64 = String(s).replace(/-/g, '+').replace(/_/g, '/').padEnd(Math.ceil(String(s).length / 4) * 4, '=');
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** Short device label so the server can tell subscriptions apart. */
export function deviceLabel(ua = '') {
  for (const [re, name] of [[/iPhone/, 'iPhone'], [/iPad/, 'iPad'], [/Android/, 'Android'], [/Macintosh|Mac OS/, 'Mac'], [/Windows/, 'Windows'], [/Linux/, 'Linux']]) {
    if (re.test(ua)) return name;
  }
  return 'browser';
}

async function currentSub(nav) {
  const reg = await nav.serviceWorker.getRegistration('/');
  return reg ? reg.pushManager.getSubscription() : null;
}

/** {on, enabled}: on = this browser holds a subscription; enabled = the server has a [push] subject and sends.
 *  A failed key lookup only costs `enabled` when this browser already holds a subscription (so the row can still switch off);
 *  when unsubscribed, surface the failure/timeout so the UI offers retry instead of hanging or claiming `off`. */
export async function pushStatus({ nav, api, timeoutMs = PUSH_TIMEOUT_MS, timers } = {}) {
  let keyErr = null;
  const [sub, vk] = await Promise.all([
    withTimeout(() => currentSub(nav), timeoutMs, 'service worker timed out', timers),
    withTimeout((signal) => api('/api/v1/push/vapid-key', signal ? { signal } : {}), timeoutMs, 'push key timed out', timers)
      .catch((e) => { keyErr = e; return null; }),
  ]);
  if (sub) return { on: true, enabled: !!vk?.enabled };
  if (keyErr) throw keyErr;
  return { on: false, enabled: !!vk?.enabled };
}

/** Resolve once `reg` has an active worker: pushManager.subscribe rejects while a first-visit worker is still installing. */
export function activated(reg) {
  if (reg.active) return Promise.resolve(reg);
  const sw = reg.installing || reg.waiting;
  if (!sw) return Promise.reject(new Error('service worker failed to install'));
  return new Promise((resolve, reject) => {
    const check = () => {
      if (sw.state === 'activated') { sw.removeEventListener('statechange', check); resolve(reg); }
      else if (sw.state === 'redundant') { sw.removeEventListener('statechange', check); reject(new Error('service worker failed to install')); }
    };
    sw.addEventListener('statechange', check);
    check();
  });
}

/** Turn alerts on: register the worker, subscribe with the server's VAPID key, save the subscription. */
export async function enablePush({ nav, api, Notification, timeoutMs = PUSH_TIMEOUT_MS, timers } = {}) {
  // Ask first, while the tap's user activation is still fresh (iOS refuses the prompt after awaits).
  if (Notification && Notification.permission !== 'granted') {
    if ((await Notification.requestPermission()) !== 'granted') throw new Error('notifications blocked');
  }
  const reg = await withTimeout(() => nav.serviceWorker.register(SW_URL).then(activated), timeoutMs, 'service worker timed out', timers);
  const { key } = await withTimeout((signal) => api('/api/v1/push/vapid-key', signal ? { signal } : {}), timeoutMs, 'push key timed out', timers);
  if (!key) throw new Error('server has no push key');
  const had = await withTimeout(() => reg.pushManager.getSubscription(), timeoutMs, 'push subscription timed out', timers);
  const sub = had || (await withTimeout(
    () => reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: b64urlToBytes(key) }),
    timeoutMs,
    'push subscribe timed out',
    timers,
  ));
  let res;
  try {
    res = await withTimeout((signal) => api('/api/v1/push/subscribe', {
      method: 'POST',
      body: JSON.stringify({ ...sub.toJSON(), label: deviceLabel(nav.userAgent), actor: 'ui' }),
      ...(signal ? { signal } : {}),
    }), timeoutMs, 'push subscribe timed out', timers);
  } catch (e) {
    // The server never saved it: drop the subscription we just made so the row doesn't read "on".
    if (!had) await withTimeout(() => sub.unsubscribe(), timeoutMs, 'push unsubscribe timed out', timers).catch(() => {});
    throw e;
  }
  return { on: true, enabled: !!res.enabled };
}

/** Turn alerts off: forget the subscription on the server, then drop it in the browser.
 *  Server first, so a failed DELETE leaves both sides subscribed and the row still truthfully "on". */
export async function disablePush({ nav, api, timeoutMs = PUSH_TIMEOUT_MS, timers } = {}) {
  const sub = await withTimeout(() => currentSub(nav), timeoutMs, 'service worker timed out', timers);
  if (!sub) return { on: false };
  const { endpoint } = sub;
  await withTimeout((signal) => api('/api/v1/push/subscribe', {
    method: 'DELETE',
    body: JSON.stringify({ endpoint, actor: 'ui' }),
    ...(signal ? { signal } : {}),
  }), timeoutMs, 'push unsubscribe timed out', timers);
  await withTimeout(() => sub.unsubscribe(), timeoutMs, 'push unsubscribe timed out', timers);
  return { on: false };
}

/** Row value text for the settings sheet. */
export function pushLabel(st) {
  if (!st) return '…';
  if (st.error) return /timed out/i.test(st.error) ? 'timed out · retry ↻' : 'failed · retry ↻';
  if (!st.on) return 'off';
  return st.enabled ? '● on' : 'saved · server off';
}
