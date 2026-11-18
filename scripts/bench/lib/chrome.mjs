// chrome.mjs: launches Chrome for Testing with a temporary profile and drives it over the
// raw Chrome DevTools Protocol (Node's built-in WebSocket; nothing to install).
// Exposes the driver interface web.mjs uses: navigate / evaluate / network / close.
// Not run on its own; see ../web.mjs.

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { BENCH_DIR, SCRATCH, killAndWait, log, now, sleep, sh } from './common.mjs';

export const CHROME_APP =
  process.env.BENCH_CHROME ||
  path.join(os.homedir(), 'Library/Caches/ms-playwright/chromium-1248/chrome-mac-arm64/Google Chrome for Testing.app');
const CHROME_BIN = path.join(CHROME_APP, 'Contents/MacOS/Google Chrome for Testing');

class CDP {
  constructor(ws) {
    this.ws = ws;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Set();
    ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.id) {
        const p = this.pending.get(msg.id);
        if (!p) return;
        this.pending.delete(msg.id);
        if (msg.error) p.reject(new Error(`${p.method}: ${msg.error.message}`));
        else p.resolve(msg.result);
      } else {
        for (const l of this.listeners) l(msg);
      }
    });
  }
  static connect(url) {
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(url);
      ws.addEventListener('open', () => resolve(new CDP(ws)));
      ws.addEventListener('error', (e) => reject(new Error(`CDP connect failed: ${e.message || url}`)));
    });
  }
  send(method, params = {}, sessionId) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject, method });
      this.ws.send(JSON.stringify({ id, method, params, sessionId }));
    });
  }
  on(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }
  close() {
    try {
      this.ws.close();
    } catch {}
  }
}

/** Resource types the report splits the page's network traffic into. */
const bucket = (type) =>
  ({ Script: 'script', Document: 'document', XHR: 'xhr_fetch', Fetch: 'xhr_fetch', Image: 'image', Font: 'font',
     Stylesheet: 'css', Media: 'media' })[type] || 'other';

/**
 * Launches Chrome (headful, 1440x900, autoplay allowed, logged out). `profileDir` is a
 * fresh temporary directory unless the caller passes one to reuse (warm runs).
 */
export async function launchChrome({ profileDir, keepProfile = false } = {}) {
  const fresh = !profileDir;
  fs.mkdirSync(SCRATCH, { recursive: true });
  profileDir ||= fs.mkdtempSync(path.join(SCRATCH, 'chrome-profile-'));
  try {
    fs.unlinkSync(path.join(profileDir, 'DevToolsActivePort'));
  } catch {}
  const args = [
    `--user-data-dir=${profileDir}`,
    '--remote-debugging-port=0',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-search-engine-choice-screen', // first-run dialog in the EEA; would cover the page
    '--use-mock-keychain', // never touch (or prompt for) the login keychain
    '--password-store=basic',
    '--autoplay-policy=no-user-gesture-required',
    '--window-size=1440,900',
    '--window-position=60,60',
    '--lang=en-US',
    'about:blank',
  ];
  const t0 = now();
  const proc = spawn(CHROME_BIN, args, { stdio: 'ignore', detached: false });
  let port;
  let browserPath;
  for (let i = 0; i < 600; i++) {
    try {
      const [p, wsPath] = fs.readFileSync(path.join(profileDir, 'DevToolsActivePort'), 'utf8').trim().split('\n');
      if (p && wsPath) {
        port = Number(p);
        browserPath = wsPath;
        break;
      }
    } catch {}
    if (proc.exitCode != null) throw new Error(`Chrome exited with ${proc.exitCode} during launch`);
    await sleep(50);
  }
  if (!port) throw new Error('Chrome did not write DevToolsActivePort within 30 s');
  const cdp = await CDP.connect(`ws://127.0.0.1:${port}${browserPath}`);
  const version = await cdp.send('Browser.getVersion');

  // Attach to the one tab.
  let target;
  for (let i = 0; i < 100 && !target; i++) {
    const { targetInfos } = await cdp.send('Target.getTargets');
    target = targetInfos.find((t) => t.type === 'page');
    if (!target) await sleep(50);
  }
  if (!target) throw new Error('no page target');
  const { sessionId } = await cdp.send('Target.attachToTarget', { targetId: target.targetId, flatten: true });
  const S = (method, params) => cdp.send(method, params, sessionId);
  const launchMs = now() - t0;

  // Network accounting for the tab (main frame and same-process frames).
  const net = { requests: new Map(), started: 0, finished: 0, failed: 0, encoded: 0, t0: null };
  // Out-of-process iframes and workers get their own sessions; count their requests too.
  const sessions = new Set([sessionId]);
  const off = cdp.on((msg) => {
    if (!sessions.has(msg.sessionId)) return;
    const p = msg.params;
    switch (msg.method) {
      case 'Target.attachedToTarget': {
        sessions.add(p.sessionId);
        cdp.send('Network.enable', {}, p.sessionId).catch(() => {});
        cdp.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, p.sessionId).catch(() => {});
        break;
      }
      case 'Target.detachedFromTarget': {
        sessions.delete(p.sessionId);
        break;
      }
      case 'Network.requestWillBeSent': {
        if (!net.requests.has(p.requestId)) net.started++;
        net.requests.set(p.requestId, { type: p.type, url: p.request.url, encoded: 0, decoded: 0, ts: p.timestamp, done: false });
        break;
      }
      case 'Network.responseReceived': {
        const r = net.requests.get(p.requestId);
        if (r) {
          r.type = p.type || r.type;
          r.fromCache = p.response.fromDiskCache || p.response.fromPrefetchCache || false;
          r.fromSW = p.response.fromServiceWorker || false;
        }
        break;
      }
      case 'Network.dataReceived': {
        const r = net.requests.get(p.requestId);
        if (r) {
          r.decoded += p.dataLength;
          r.encoded += p.encodedDataLength; // running total: media requests stay open for minutes
        }
        break;
      }
      case 'Network.loadingFinished': {
        const r = net.requests.get(p.requestId);
        if (r) {
          r.encoded = Math.max(r.encoded, p.encodedDataLength); // final: headers included
          r.done = true;
          r.endTs = p.timestamp;
          net.finished++;
        }
        break;
      }
      case 'Network.loadingFailed': {
        const r = net.requests.get(p.requestId);
        if (r) {
          r.failed = true;
          net.failed++;
        }
        break;
      }
    }
  });
  await S('Page.enable');
  await S('Network.enable', { maxTotalBufferSize: 0, maxResourceBufferSize: 0 });
  await S('Performance.enable');
  await S('Runtime.enable');
  await S('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
  await S('Page.addScriptToEvaluateOnNewDocument', {
    source: fs.readFileSync(path.join(BENCH_DIR, 'page-probes.js'), 'utf8'),
  });

  const driver = {
    name: 'chrome',
    engine: 'Chrome for Testing',
    version: version.product,
    userAgent: version.userAgent,
    flags: args.filter((a) => a.startsWith('--') && !a.startsWith('--user-data-dir')),
    pid: proc.pid,
    roots: [proc.pid],
    profileDir,
    freshProfile: fresh,
    launchMs,

    async navigate(url) {
      const r = await S('Page.navigate', { url });
      if (r.errorText) throw new Error(`navigate ${url}: ${r.errorText}`);
    },

    /** Brings the tab's window to the front (a covered window is not painted). */
    async activate() {
      await S('Page.bringToFront').catch(() => {});
    },

    /** A real (trusted) mouse click at viewport coordinates. */
    async clickAt(x, y) {
      const ev = (type, extra = {}) => S('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1, ...extra });
      await S('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
      await ev('mousePressed', { buttons: 1 });
      await ev('mouseReleased');
    },

    /** Evaluates an expression returning a JSON string (see snippets.mjs). */
    async evaluate(expression) {
      const r = await S('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (r.exceptionDetails) throw new Error(`page script failed: ${r.exceptionDetails.exception?.description || r.exceptionDetails.text}`);
      const v = r.result.value;
      return typeof v === 'string' ? JSON.parse(v) : v;
    },

    /** Requests and bytes so far, by resource type (CDP Network events for this tab). */
    network() {
      const by = {};
      let encoded = 0;
      let decoded = 0;
      let count = 0;
      for (const r of net.requests.values()) {
        if (r.url.startsWith('data:') || r.url.startsWith('blob:') || r.url.startsWith('chrome')) continue;
        const b = (by[bucket(r.type)] ||= { requests: 0, transferred: 0, decoded: 0 });
        b.requests++;
        b.transferred += r.encoded;
        b.decoded += r.decoded;
        count++;
        encoded += r.encoded;
        decoded += r.decoded;
      }
      return { requests: count, transferred_bytes: encoded, decoded_bytes: decoded, failed: net.failed, by_type: by };
    },

    /** Main-thread time so far (Performance.getMetrics): script, layout, style, total task. */
    async mainThread() {
      const { metrics } = await S('Performance.getMetrics');
      const m = Object.fromEntries(metrics.map((x) => [x.name, x.value]));
      return {
        script_s: m.ScriptDuration,
        layout_s: m.LayoutDuration,
        style_s: m.RecalcStyleDuration,
        task_s: m.TaskDuration,
        js_heap_used_mb: m.JSHeapUsedSize / 2 ** 20,
        dom_nodes: m.Nodes,
      };
    },

    /** The renderer process showing the tab: the busiest "--type=renderer" helper. */
    mainRenderer(tree) {
      const renderers = tree.processes.filter((p) => (p.kind || '').includes('--type=renderer'));
      renderers.sort((a, b) => (b.cpu_s ?? 0) - (a.cpu_s ?? 0));
      return renderers[0]?.pid ?? null;
    },

    async close() {
      off();
      try {
        await Promise.race([cdp.send('Browser.close'), sleep(3000)]);
      } catch {}
      cdp.close();
      await killAndWait(proc.pid, 'SIGTERM', 8000);
      if (fresh && !keepProfile) {
        for (let i = 0; i < 5; i++) {
          try {
            fs.rmSync(profileDir, { recursive: true, force: true });
            break;
          } catch {
            await sleep(500);
          }
        }
      }
    },
  };
  log(`chrome ${version.product} pid ${proc.pid} up in ${launchMs.toFixed(0)} ms`);
  return driver;
}

export async function chromeVersion() {
  return sh(CHROME_BIN, ['--version'], { optional: true });
}
