// webkit.mjs: starts webkit-host (a WKWebView window: Safari's engine with a throwaway,
// non-persistent data store) and exposes the same driver interface as chrome.mjs:
// navigate / evaluate / close. WebKit has no DevTools protocol to count requests or
// main-thread time from outside, so those two Chrome-only metrics are absent here; the
// in-page timings and all process metrics are measured the same way.
// Not run on its own; see ../web.mjs. Needs $BENCH_SCRATCH/bin/webkit-host (build.sh helpers).

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { BENCH_DIR, SCRATCH, killAndWait, log, now, sh, sleep } from './common.mjs';

export async function launchWebKit() {
  const bin = path.join(SCRATCH, 'bin', 'webkit-host');
  if (!fs.existsSync(bin)) throw new Error(`${bin} missing: run scripts/bench/build.sh helpers`);
  const safari = await sh('/usr/bin/defaults', ['read', '/Applications/Safari.app/Contents/Info', 'CFBundleShortVersionString'], { optional: true });
  // Safari's user agent ends "Version/<major.minor> Safari/605.1.15"; WKWebView's stops before it.
  const uaSuffix = `Version/${(safari || '26.0').split('.').slice(0, 2).join('.')} Safari/605.1.15`;
  const t0 = now();
  const proc = spawn(bin, ['--probes', path.join(BENCH_DIR, 'page-probes.js'), '--ua-suffix', uaSuffix], {
    stdio: ['pipe', 'pipe', 'ignore'],
  });
  let nextId = 1;
  const pending = new Map();
  let ready;
  const readyP = new Promise((r) => (ready = r));
  let buf = '';
  proc.stdout.setEncoding('utf8');
  proc.stdout.on('data', (chunk) => {
    buf += chunk;
    let nl;
    while ((nl = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, nl);
      buf = buf.slice(nl + 1);
      let msg;
      try {
        msg = JSON.parse(line);
      } catch {
        continue;
      }
      if (msg.event === 'ready') ready(msg);
      else if (msg.event) log(`webkit-host: ${msg.event}`);
      else if (pending.has(msg.id)) {
        const p = pending.get(msg.id);
        pending.delete(msg.id);
        if (msg.ok) p.resolve(msg.value);
        else p.reject(new Error(msg.error || 'webkit-host error'));
      }
    }
  });
  proc.on('exit', () => {
    for (const p of pending.values()) p.reject(new Error('webkit-host exited'));
    pending.clear();
  });
  const call = (cmd, extra = {}, timeoutMs = 15000) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`webkit-host: ${cmd} timed out`));
      }, timeoutMs);
      pending.set(id, {
        resolve: (v) => (clearTimeout(timer), resolve(v)),
        reject: (e) => (clearTimeout(timer), reject(e)),
      });
      proc.stdin.write(JSON.stringify({ id, cmd, ...extra }) + '\n');
    });
  await Promise.race([readyP, sleep(30000).then(() => Promise.reject(new Error('webkit-host did not start within 30 s')))]);
  const launchMs = now() - t0;
  const info = await call('info');

  const driver = {
    name: 'webkit',
    engine: 'WKWebView (system WebKit, the engine Safari uses)',
    version: `WebKit ${info.webkit_version} (Safari ${info.safari_version})`,
    userAgent: info.user_agent,
    flags: ['non-persistent data store', 'autoplay allowed', `user agent suffix "${uaSuffix}"`, 'window 1440x900'],
    notes: 'Not Safari itself: no Safari UI, extensions or content blockers.',
    pid: proc.pid,
    roots: [proc.pid],
    launchMs,
    navigate: (url) => call('navigate', { url }),
    async evaluate(expression) {
      const v = await call('eval', { js: expression });
      return typeof v === 'string' ? JSON.parse(v) : v;
    },
    info: () => call('info'),
    /** A real (trusted) mouse click at viewport coordinates. */
    clickAt: (x, y) => call('click', { x, y }).catch(() => {}),
    /** Brings the window to the front (a covered window is not painted). */
    activate: () => call('activate').catch(() => {}),
    /** The tab's web content process. */
    mainRenderer(tree) {
      const pids = tree.processes.map((p) => p.pid);
      return pids.includes(driver.webContentPid) ? driver.webContentPid : null;
    },
    webContentPid: info.web_content_pid ?? null,
    async refreshInfo() {
      try {
        driver.webContentPid = (await call('info')).web_content_pid ?? driver.webContentPid;
      } catch {}
    },
    async close() {
      try {
        await Promise.race([call('quit'), sleep(2000)]);
      } catch {}
      await killAndWait(proc.pid, 'SIGTERM', 5000);
    },
  };
  log(`webkit ${driver.version} pid ${proc.pid} up in ${launchMs.toFixed(0)} ms`);
  return driver;
}
