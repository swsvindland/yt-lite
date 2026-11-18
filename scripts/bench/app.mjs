#!/usr/bin/env node
// app.mjs: the yt-lite Mac app (the Release build from build.sh, bundle id
// local.ytlite.bench, its own sandbox container), signed out, fed by six public channels
// listed in its config.toml.
//
// What it measures (per scenario):
//   setup      measures nothing: creates the container (first launch), checks the app came
//              up signed out, writes config.toml ([feed] extra_channels) and turns smart
//              downloads off, loads the feed once and keeps a copy of that state for the
//              "warm" runs.
//   browse     launch to the Subscriptions feed, then after 30 s idle: phys_footprint of
//              the app process (and of the system helpers macOS attributes to it),
//              CPU-seconds since launch, bytes received (nettop). --state cold starts from
//              an empty database and caches (first launch); --state warm from the copy
//              setup kept (a returning user). The app has no instrumentation, so its
//              timings are outside observations: process up, window on screen, feed rows in
//              its database, network quiet.
//   playback   launch with the app's own hook that plays the first Explore video; once it
//              has played for 20 s: CPU-seconds, energy and memory of the app's process tree
//              over 60 s, with every other process's CPU over the same 60 s (the system
//              does part of AVPlayer's work in its own daemons). Writes the video ids it
//              played to $BENCH_SCRATCH/video-ids.txt (one per run) for web.mjs.
//   size       the app bundle on disk (du), its executable as built and stripped.
//
// How to run (after build.sh):
//   node scripts/bench/app.mjs --scenario setup
//   node scripts/bench/app.mjs --scenario browse --state cold|warm [--runs 3]
//   node scripts/bench/app.mjs --scenario playback [--runs 3] [--settle 20] [--window 60] [--tag early]
//   node scripts/bench/app.mjs --scenario size
//   ... --rerun invalid|2,3     redo only the runs not counted (or those numbered) of an
//                               existing result file; the replaced runs stay in it
// Results: docs/benchmarks/data/ytlite-<scenario>.json (or $BENCH_OUT).
//
// Safety: it only ever touches ~/Library/Containers/local.ytlite.bench. After every launch
// it checks (row counts only) that the database has no subscribed channels and no feed
// videos from channels other than the seeded ones, i.e. that the app is not signed in to
// anyone's account; if that fails it quits the app, wipes the bench data and stops.

import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  REPO, SCRATCH, hostBusySeconds, killAndWait, log, now, parseArgs, procTree, procWindow, rerunPlan, runSlots, sh, sleep,
  startNettop, summarize, treeSummary, visibilityProblem, windowVisibility, writeResult,
} from './lib/common.mjs';
import { describe } from './lib/avplayer.mjs';

const execFileP = promisify(execFile);
const BUNDLE_ID = 'local.ytlite.bench';
const CONTAINER = path.join(os.homedir(), 'Library/Containers', BUNDLE_ID, 'Data');
const DATA = path.join(CONTAINER, 'Library/Application Support/yt-lite');
const DB = path.join(DATA, 'data/cache.sqlite3');
const PREFS = path.join(CONTAINER, 'Library/Preferences', `${BUNDLE_ID}.plist`);
const WARM = path.join(SCRATCH, 'app-warm-state');
const WINLIST = path.join(SCRATCH, 'bin/winlist');

/** The feed: six large public channels (ids checked against their RSS feeds). */
const CHANNELS = {
  'UCHnyfMqiRRG1u-2MsSQLbXA': 'Veritasium',
  UCsXVk37bltHxD1rDPwtNM8Q: 'Kurzgesagt – In a Nutshell',
  UCYO_jab_esuFRV4b17AJtAw: '3Blue1Brown',
  UCLA_DiR1FfKNvjuUpBHmylQ: 'NASA',
  'UC9-y-6csu5WGm29I7JiwpnA': 'Computerphile',
  UCy0tKL1T7wFoYcxCe0xjN6Q: 'Technology Connections',
};

function findApp() {
  if (process.env.BENCH_APP) return process.env.BENCH_APP;
  const dir = path.join(SCRATCH, 'DerivedData/Build/Products/Release');
  const apps = fs.existsSync(dir) ? fs.readdirSync(dir).filter((f) => f.endsWith('.app')) : [];
  if (apps.length !== 1) throw new Error(`expected one .app in ${dir}: run scripts/bench/build.sh app`);
  return path.join(dir, apps[0]);
}

async function appInfo(app) {
  const plist = path.join(app, 'Contents/Info.plist');
  const get = (k) => sh('/usr/libexec/PlistBuddy', ['-c', `Print :${k}`, plist]);
  const id = await get('CFBundleIdentifier');
  if (id !== BUNDLE_ID) throw new Error(`${app} has bundle id ${id}; this script only runs ${BUNDLE_ID}`);
  const exe = path.join(app, 'Contents/MacOS', await get('CFBundleExecutable'));
  // Where it was built from: a path for this script (install size), a description for the
  // result files (build.sh takes it from BENCH_APP_NOTE).
  const read = (f) => {
    try {
      return fs.readFileSync(path.join(SCRATCH, f), 'utf8').trim();
    } catch {
      return null;
    }
  };
  const source = read('app-source.txt');
  const note = read('app-source-note.txt') || (source === REPO ? 'the repository' : 'a copy of the repository outside it (BENCH_APP_SRC, see build.sh)');
  return {
    name: 'yt-lite',
    engine: 'yt-lite Mac app (SwiftUI + Rust core, AVPlayer)',
    version: `${await get('CFBundleShortVersionString')} (${await get('CFBundleVersion')})`,
    bundle_id: id,
    configuration: 'Release, arm64, ad-hoc signed, App Sandbox, DEBUG Swift condition for the launch hooks only',
    built_from: note,
    // not written to the result files:
    paths: { exe, app, source },
  };
}

/** The subject as the result files describe it: no paths of this machine. */
const publicInfo = ({ paths, ...rest }) => rest;

// ---- the bench container -------------------------------------------------------------

async function sql(query) {
  if (!fs.existsSync(DB)) return null;
  try {
    const { stdout } = await execFileP('/usr/bin/sqlite3', ['-readonly', '-cmd', '.timeout 2000', DB, query], { timeout: 10000 });
    return stdout.trim();
  } catch {
    return null;
  }
}

/** Row counts that show whose data the app holds. Never reads titles or ids out. */
async function accountCheck() {
  const ids = Object.keys(CHANNELS).map((id) => `'${id}'`).join(',');
  const subscribed = await sql('SELECT count(*) FROM channels WHERE subscribed=1');
  const foreign = await sql(
    `SELECT count(*) FROM feed_items f JOIN videos v ON v.id=f.video_id WHERE f.source='subscriptions' AND v.channel_id NOT IN (${ids})`,
  );
  const feed = await sql(`SELECT count(*) FROM feed_items WHERE source='subscriptions'`);
  const ok = subscribed === '0' && foreign === '0';
  return { ok, subscribed_channels: Number(subscribed), feed_videos: Number(feed), feed_videos_from_other_channels: Number(foreign), db_present: subscribed != null };
}

function wipeData({ keepConfig = true } = {}) {
  // Only ever inside the bench container.
  if (!DATA.includes(`/Containers/${BUNDLE_ID}/Data/`)) throw new Error('refusing to wipe outside the bench container');
  for (const sub of ['data', 'cache', 'icloud']) fs.rmSync(path.join(DATA, sub), { recursive: true, force: true });
  if (!keepConfig) fs.rmSync(path.join(DATA, 'config.toml'), { force: true });
  for (const dir of ['Library/Caches', 'Library/HTTPStorages', 'Library/Saved Application State', 'Library/WebKit', 'tmp']) {
    const d = path.join(CONTAINER, dir);
    if (!fs.existsSync(d)) continue;
    for (const f of fs.readdirSync(d)) fs.rmSync(path.join(d, f), { recursive: true, force: true });
  }
}

async function saveWarmState() {
  fs.rmSync(WARM, { recursive: true, force: true });
  fs.mkdirSync(WARM, { recursive: true });
  await sh('/usr/bin/rsync', ['-a', path.join(DATA, 'data'), path.join(DATA, 'cache'), path.join(WARM, 'yt-lite') + '/'], { optional: true });
  await sh('/usr/bin/rsync', ['-a', path.join(CONTAINER, 'Library/Caches') + '/', path.join(WARM, 'Caches') + '/'], { optional: true });
}

async function restoreWarmState() {
  if (!fs.existsSync(path.join(WARM, 'yt-lite/data/cache.sqlite3'))) throw new Error('no warm state: run app.mjs --scenario setup first');
  wipeData();
  await sh('/usr/bin/rsync', ['-a', path.join(WARM, 'yt-lite') + '/', DATA + '/']);
  await sh('/usr/bin/rsync', ['-a', path.join(WARM, 'Caches') + '/', path.join(CONTAINER, 'Library/Caches') + '/'], { optional: true });
}

// ---- launching -----------------------------------------------------------------------

async function pidsOf(exe) {
  const out = await sh('/usr/bin/pgrep', ['-f', `^${exe.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`], { optional: true });
  return (out || '').split('\n').map(Number).filter(Boolean);
}

async function windows(pid) {
  try {
    return JSON.parse(await sh(WINLIST, [String(pid)], { timeout: 10000 }));
  } catch {
    return null;
  }
}

async function launch(info, args) {
  const running = await pidsOf(info.paths.exe);
  if (running.length) throw new Error(`the bench app is already running (pid ${running.join(', ')})`);
  const t0 = now();
  // -n: a new instance from exactly this bundle; -F and the persistence flag: no restored windows.
  await sh('/usr/bin/open', ['-n', '-F', '-a', info.paths.app, '--args', '-ApplePersistenceIgnoreState', 'YES', ...args]);
  let pid = null;
  while (!pid && now() - t0 < 30000) {
    pid = (await pidsOf(info.paths.exe))[0] ?? null;
    if (!pid) await sleep(50);
  }
  if (!pid) throw new Error('the app did not start within 30 s');
  return { pid, t0, pid_ms: now() - t0 };
}

async function quit(pid) {
  await killAndWait(pid, 'SIGTERM', 8000);
}

/** After a launch: stop everything if the app holds an account's data. */
async function guard(pid) {
  const c = await accountCheck();
  if (c.db_present && !c.ok) {
    await quit(pid);
    wipeData({ keepConfig: false });
    fs.rmSync(PREFS, { force: true });
    fs.rmSync(WARM, { recursive: true, force: true });
    throw new Error(
      `the app's database holds data that is not the seeded feed (subscribed channels: ${c.subscribed_channels}, ` +
        `feed videos from other channels: ${c.feed_videos_from_other_channels}). It is probably signed in to an account. ` +
        'The app was quit and the bench data wiped; nothing was measured. See the warning in build.sh.',
    );
  }
  return c;
}

// ---- setup ---------------------------------------------------------------------------

async function setup(info) {
  if (!fs.existsSync(CONTAINER)) {
    log('first launch: lets macOS create the sandbox container');
    const a = await launch(info, ['-ScreenshotSection', 'subscriptions']);
    for (let i = 0; i < 60 && !fs.existsSync(path.join(DATA, 'config.toml')); i++) await sleep(500);
    await sleep(15000); // an account's subscriptions would have arrived by now
    const c = await guard(a.pid);
    await quit(a.pid);
    log(`first launch: signed out (subscribed channels: ${c.subscribed_channels})`);
  }
  // Smart downloads are on by default and would start fetching videos in the background.
  // (The launch argument "-smartDownloads NO" does not work: the app wants a real boolean.)
  const smartOff = async () => /"smartDownloads" => (false|0)/.test((await sh('/usr/bin/plutil', ['-p', PREFS], { optional: true })) || '');
  await sh('/usr/bin/defaults', ['write', BUNDLE_ID, 'smartDownloads', '-bool', 'NO']);
  for (let i = 0; i < 10 && !(await smartOff()); i++) await sleep(300);
  if (!(await smartOff())) {
    // `defaults` did not resolve the sandbox container: write the container's plist itself.
    const stray = path.join(os.homedir(), 'Library/Preferences', `${BUNDLE_ID}.plist`);
    await sh('/usr/bin/defaults', ['delete', BUNDLE_ID, 'smartDownloads'], { optional: true });
    if (fs.existsSync(stray) && fs.statSync(stray).size < 200) fs.rmSync(stray, { force: true });
    await sh('/usr/bin/defaults', ['write', PREFS.replace(/\.plist$/, ''), 'smartDownloads', '-bool', 'NO']);
  }
  if (!(await smartOff())) throw new Error(`could not turn smart downloads off in ${PREFS}`);
  // The feed: channel ids in config.toml, no sign-in.
  const cfgFile = path.join(DATA, 'config.toml');
  const list = `extra_channels = [${Object.keys(CHANNELS).map((id) => `"${id}"`).join(', ')}]`;
  let cfg = fs.existsSync(cfgFile) ? fs.readFileSync(cfgFile, 'utf8') : '';
  if (/^\s*extra_channels\s*=.*$/m.test(cfg)) cfg = cfg.replace(/^\s*extra_channels\s*=.*$/m, list);
  else if (/^\[feed\]\s*$/m.test(cfg)) cfg = cfg.replace(/^\[feed\]\s*$/m, `[feed]\n${list}`);
  else cfg += `\n[feed]\n${list}\n`;
  fs.mkdirSync(DATA, { recursive: true });
  fs.writeFileSync(cfgFile, cfg);

  log('loading the feed once (not measured) to keep a warm copy');
  wipeData();
  const a = await launch(info, ['-ScreenshotSection', 'subscriptions']);
  let c;
  try {
    await waitForFeed(a, 120000);
    await sleep(10000); // thumbnails
    c = await guard(a.pid);
  } finally {
    await quit(a.pid);
  }
  if (!c.feed_videos) throw new Error('the feed stayed empty: config.toml was not picked up, or the network is down');
  await sleep(1000);
  await saveWarmState();
  log(`setup done: ${c.feed_videos} feed videos from the ${Object.keys(CHANNELS).length} seeded channels; warm copy in ${WARM}`);
  return c;
}

/** Waits until the Subscriptions feed has rows in the database and has stopped growing. */
async function waitForFeed(a, timeoutMs = 120000) {
  let first = null;
  let last = -1;
  let stableSince = null;
  while (now() - a.t0 < timeoutMs) {
    const n = Number((await sql(`SELECT count(*) FROM feed_items WHERE source='subscriptions'`)) || 0);
    if (n > 0 && first == null) first = now() - a.t0;
    if (n > 0 && n === last) {
      stableSince ??= now();
      if (now() - stableSince >= 3000) return { first_rows_ms: first, stable_ms: stableSince - a.t0, rows: n };
    } else stableSince = null;
    last = n;
    await sleep(250);
  }
  throw new Error(`the feed did not load within ${timeoutMs / 1000} s (rows: ${last})`);
}

// ---- A. browse -----------------------------------------------------------------------

async function browseRun(info, state, idleS) {
  if (state === 'cold') wipeData();
  else await restoreWarmState();
  const nettop = startNettop('ytlite-browse');
  await sleep(1200);
  const run = { state };
  const busy0 = hostBusySeconds();
  const a = await launch(info, ['-ScreenshotSection', 'subscriptions']);
  try {
    let windowMs = null;
    let win = null;
    while (windowMs == null && now() - a.t0 < 30000) {
      win = await windows(a.pid);
      if (win?.windows?.some((w) => w.width >= 600)) windowMs = now() - a.t0;
      else await sleep(100);
    }
    const feed = await waitForFeed(a);
    run.timing_proxy_ms = {
      // Seen from outside the app, from `open` being issued. Not paint timings.
      process_started: Math.round(a.pid_ms),
      window_on_screen: windowMs == null ? null : Math.round(windowMs),
      // Warm: the rows are already in the database at launch, so there is nothing to time.
      feed_first_rows_in_database: state === 'cold' ? Math.round(feed.first_rows_ms) : null,
      feed_complete_in_database: state === 'cold' ? Math.round(feed.stable_ms) : null,
    };
    run.feed_videos = feed.rows;
    log(`feed ready (${feed.rows} videos${state === 'cold' ? `, ${run.timing_proxy_ms.feed_complete_in_database} ms` : ', cached'}); idling ${idleS} s`);
    await sleep(idleS * 1000);

    run.window_visibility = await windowVisibility(a.pid);
    run.invalid = visibilityProblem(run.window_visibility) || undefined;
    const tree = await procTree([a.pid]);
    run.after_idle = treeSummary(tree, a.pid);
    run.launch_to_idle_s = Number(((now() - a.t0) / 1000).toFixed(1));
    // every process on the machine, launch to idle: shows how quiet it was around this run
    run.machine_busy_cpu_s = Number((hostBusySeconds() - busy0).toFixed(2));
    const bytes = await nettop.stop();
    run.process_tree_network = bytes(tree.processes.map((p) => p.pid));
    run.account_check = await guard(a.pid);
  } finally {
    await quit(a.pid);
    await nettop.stop();
  }
  return run;
}

async function browse(info, args) {
  const runs = Number(args.runs || 1);
  const idleS = Number(args.idle || 30);
  const state = args.state || 'cold';
  const slots = runSlots(rerunPlan(`ytlite-browse-${state}`, args), runs);
  for (const [n, i] of slots.todo.entries()) {
    log(`yt-lite browse (${state}) run ${i + 1} (${n + 1}/${slots.todo.length})`);
    try {
      slots.put(i, await browseRun(info, state, idleS));
    } catch (e) {
      log(`run failed: ${e.message}`);
      slots.put(i, { error: e.message });
      if (/not the seeded feed/.test(e.message)) break;
    }
    if (n + 1 < slots.todo.length) await sleep(10000);
  }
  const out = slots.out;
  await writeResult(`ytlite-browse-${state}`, {
    subject: publicInfo(info),
    scenario: 'browse',
    params: {
      section: 'Subscriptions', state, idle_s: idleS, signed_in: false, channels: CHANNELS,
      smart_downloads: 'off (on by default; they would download videos in the background)',
    },
    ...slots.extra(),
    invalid_runs: out.filter((r) => r.invalid).length,
    summary: summarize(out.filter((r) => !r.invalid), (r) => ({
      process_started_ms: r.timing_proxy_ms.process_started,
      window_on_screen_ms: r.timing_proxy_ms.window_on_screen,
      feed_first_rows_in_database_ms: r.timing_proxy_ms.feed_first_rows_in_database,
      feed_complete_in_database_ms: r.timing_proxy_ms.feed_complete_in_database,
      memory_app_process_mb: r.after_idle.main_footprint_mb,
      memory_with_attributed_helpers_mb: r.after_idle.footprint_mb,
      processes: r.after_idle.processes,
      cpu_s_launch_to_idle: r.after_idle.cpu_s,
      energy_j_launch_to_idle: r.after_idle.energy_j,
      process_tree_received_kb: r.process_tree_network.bytes_in / 1024,
      feed_videos: r.feed_videos,
      machine_busy_cpu_s: r.machine_busy_cpu_s,
    }), 2),
    runs: out,
  });
}

// ---- B. playback ---------------------------------------------------------------------

async function playbackRun(info, { settleS, windowS }) {
  await restoreWarmState(); // no history: the video starts from the beginning
  const run = {};
  const a = await launch(info, ['-ScreenshotSection', 'explore', '-ScreenshotPlayFirst', 'YES']);
  try {
    // The hook plays the first Explore video about 2 s after launch; the core marks it played.
    let id = null;
    while (!id && now() - a.t0 < 90000) {
      id = (await sql('SELECT id FROM videos WHERE played_at IS NOT NULL ORDER BY played_at DESC LIMIT 1')) || null;
      if (!id) await sleep(250);
    }
    if (!id) throw new Error('the app did not start a video within 90 s (Explore empty, or the resolver failed)');
    run.video_id = id;
    run.resolved_after_launch_ms = Math.round(now() - a.t0);
    const meta = await sql(`SELECT coalesce(duration_secs, 0) || '|' || live FROM videos WHERE id='${id.replace(/'/g, '')}'`);
    run.duration_s = Number((meta || '0|0').split('|')[0]);
    run.live = (meta || '').endsWith('|1');
    // The player window.
    let player = null;
    while (!player && now() - a.t0 < 120000) {
      const w = await windows(a.pid);
      player = w?.windows?.length >= 2 ? w : null;
      if (!player) await sleep(250);
    }
    if (!player) throw new Error('no player window appeared');
    log(`playing ${id}; settling ${settleS} s`);
    // A covered window is not painted. The app was just launched, so it normally is in
    // front; only if something else covers the player is it brought forward again.
    const early = await windowVisibility(a.pid);
    if (visibilityProblem(early)) {
      await sh('/usr/bin/open', ['-a', info.paths.app], { optional: true });
      run.reactivated = true;
    }
    await sleep(settleS * 1000);

    const before = await windowVisibility(a.pid);
    const nettop = startNettop('ytlite-playback', (await procTree([a.pid], { footprint: false })).processes.map((p) => p.pid));
    await sleep(2500); // two samples, so processes already running are counted from here
    const win = await procWindow([a.pid], windowS, 'yt-lite playback');
    const net = (await nettop.stop())(win.subject.processes.map((p) => p.pid));
    const after = await windowVisibility(a.pid);
    const sizes = await windows(a.pid);
    await sleep(1500);
    const resume = await sql(`SELECT coalesce(resume_secs, -1) FROM videos WHERE id='${id.replace(/'/g, '')}'`);

    const received = net.nettop_samples > 10 ? net.bytes_in : null;
    const netSeconds = net.nettop_samples; // nettop samples once a second, a little longer than the CPU window
    run.playing = {
      video_id: id,
      max_quality_setting: '1080p (the app default; AVPlayer picks the HLS variant up to that)',
      windows: sizes?.windows?.map((w) => `${w.width}x${w.height}`) ?? null, // points; the player window first
      displays: sizes?.displays ?? null,
      // The app saves the position every 30 s: shows playback was advancing in real time.
      saved_position_s: resume == null ? null : Number(resume),
      seconds_since_playback_started: Number(((now() - a.t0 - run.resolved_after_launch_ms) / 1000).toFixed(1)),
    };
    const fp = (p) => p.footprint_tool ?? p.footprint_rusage ?? 0;
    const main = win.subject.processes.find((p) => p.pid === a.pid);
    run.window = {
      seconds: win.seconds,
      cpu_s: win.subject.cpu_s,
      cpu_pct: win.subject.cpu_pct,
      energy_j: win.subject.energy_j,
      avg_power_w: win.subject.avg_power_w,
      top_power: win.subject.top_power,
      wakeups_per_s: win.subject.wakeups_per_s,
      gpu_utilization_pct: win.gpu_utilization_pct,
      received_bytes_nettop: received,
      // Average over the window; AVPlayer buffers ahead in bursts, so this is rough.
      received_over_seconds: netSeconds,
      estimated_bitrate_kbps: received == null ? null : Math.round((received * 8) / netSeconds / 1000),
      machine: win.host && { ...win.host, other_than_subject_cpu_s: Number((win.host.busy_cpu_s - win.subject.cpu_s).toFixed(2)) },
      processes: win.subject.processes,
      other_processes: win.others,
      ps_ok: win.ps_ok,
      top_samples: win.top_samples,
      window_visibility: { before, after },
    };
    // A run only counts if the player window was on screen and playback kept real time.
    // The app cannot be asked whether it is playing, so three outside signs are used:
    // the video decoder (VTDecoderXPCService, working for the app) must have been busy
    // through the window; the app saves its position every 30 s of playback, so a saved
    // position must not trail by more than that; and it also saves when playback pauses,
    // so a saved position that is not on a 30 s mark means it was paused there (a media
    // key, headphones, anything that pauses the system's Now Playing app).
    const saved = run.playing.saved_position_s;
    const elapsed = run.playing.seconds_since_playback_started;
    const decoder = win.subject.processes.filter((p) => /VTDecoderXPCService/.test(p.path)).reduce((x, p) => x + p.cpu_s, 0);
    run.window.video_decoder_cpu_s = Number(decoder.toFixed(3));
    const offMark = saved != null && saved > 0 && Math.abs(saved - 30 * Math.round(saved / 30)) > 1;
    const vis = visibilityProblem(before) || visibilityProblem(after);
    if (vis) run.invalid = vis;
    else if (decoder < 0.002 * win.seconds) run.invalid = `no video was being decoded during the window (decoder CPU ${decoder.toFixed(3)} s): playback was paused or stalled`;
    else if (offMark) run.invalid = `playback was paused at ${saved.toFixed(1)} s (the app saved that position)`;
    else if (run.live) run.invalid = 'the video is a live stream';
    else if (run.duration_s && run.duration_s < settleS + windowS + 15) run.invalid = `the video (${run.duration_s} s) is shorter than the measurement needs`;
    else if (elapsed > 45 && (saved == null || saved < elapsed - 45)) run.invalid = `playback did not keep real time (position ${saved} s saved, ${elapsed} s after it started)`;
    run.memory_at_end = {
      app_process_mb: main ? Number((fp(main) / 2 ** 20).toFixed(1)) : null,
      with_attributed_helpers_mb: Number((win.subject.processes.reduce((s, p) => s + fp(p), 0) / 2 ** 20).toFixed(1)),
      source: win.footprint_tool_ok ? 'footprint(1)' : 'proc_pid_rusage',
    };
    run.account_check = await guard(a.pid);
    log(`window: ${run.window.cpu_s} CPU-s (${run.window.cpu_pct}%), ~${run.window.estimated_bitrate_kbps} kbps, saved position ${run.playing.saved_position_s} s${run.invalid ? `; INVALID: ${run.invalid}` : ''}`);
  } finally {
    await quit(a.pid);
  }
  return run;
}

async function playback(info, args) {
  const runs = Number(args.runs || 1);
  const settleS = Number(args.settle || 20);
  const windowS = Number(args.window || 60);
  const name = `ytlite-playback${args.tag ? `-${args.tag}` : ''}`;
  const slots = runSlots(rerunPlan(name, args), runs);
  for (const [n, i] of slots.todo.entries()) {
    log(`yt-lite playback run ${i + 1} (${n + 1}/${slots.todo.length})`);
    try {
      slots.put(i, await playbackRun(info, { settleS, windowS }));
    } catch (e) {
      log(`run failed: ${e.message}`);
      slots.put(i, { error: e.message });
      if (/not the seeded feed/.test(e.message)) break;
    }
    if (n + 1 < slots.todo.length) await sleep(10000);
  }
  const out = slots.out;
  // What AVPlayer decodes for each video played (the app's player cannot be asked): the
  // same stream in the same player outside the app, once per video, after the measured runs.
  for (const r of out) {
    if (!r.video_id || r.decoded) continue;
    log(`describing ${r.video_id} (AVPlayer outside the app, 30 s, not measured)`);
    const d = await describe(r.video_id);
    r.decoded = d.error
      ? { error: d.error }
      : { codec: d.codec, width: d.width, height: d.height, fps: d.fps, variant_bitrate_kbps: d.variant_bitrate_kbps, how: d.note };
  }
  // The hook plays whatever Explore lists first, which can change from one launch to the
  // next. web.mjs plays, run by run, the id this run played; time to first frame uses the
  // first one.
  const ids = [...new Set(out.map((r) => r.video_id).filter(Boolean))];
  if (ids.length) {
    fs.mkdirSync(SCRATCH, { recursive: true });
    fs.writeFileSync(path.join(SCRATCH, `video-ids${args.tag ? `-${args.tag}` : ''}.txt`), out.map((r) => r.video_id || '-').join('\n') + '\n');
    // (a re-run never changes the id the time-to-first-frame scenarios already used)
    if (!args.rerun && (!args.tag || !fs.existsSync(path.join(SCRATCH, 'video-id.txt')))) fs.writeFileSync(path.join(SCRATCH, 'video-id.txt'), ids[0] + '\n');
  }
  await writeResult(name, {
    subject: publicInfo(info),
    scenario: 'playback',
    params: {
      how: 'launched with -ScreenshotSection explore -ScreenshotPlayFirst YES: the app plays the first Explore video in its player window',
      settle_s: settleS, window_s: windowS, signed_in: false, max_quality: 1080,
    },
    video_id: ids[0] ?? null,
    video_ids_differ_between_runs: ids.length > 1 ? ids : false,
    videos: out.map((r) => (r.video_id ? { video_id: r.video_id, duration_s: r.duration_s, live: r.live, decoded: r.decoded } : null)),
    ...slots.extra(),
    invalid_runs: out.filter((r) => r.invalid).length,
    summary: summarize(out.filter((r) => !r.invalid), (r) => ({
      cpu_s_per_window: r.window.cpu_s,
      cpu_pct: r.window.cpu_pct,
      energy_j: r.window.energy_j,
      avg_power_w: r.window.avg_power_w,
      top_power: r.window.top_power,
      machine_busy_cpu_s: r.window.machine?.busy_cpu_s,
      machine_other_than_subject_cpu_s: r.window.machine?.other_than_subject_cpu_s,
      gpu_utilization_pct: r.window.gpu_utilization_pct?.mean,
      memory_app_process_mb: r.memory_at_end.app_process_mb,
      memory_with_attributed_helpers_mb: r.memory_at_end.with_attributed_helpers_mb,
      received_mb_nettop: r.window.received_bytes_nettop == null ? null : r.window.received_bytes_nettop / 2 ** 20,
      estimated_bitrate_kbps: r.window.estimated_bitrate_kbps,
    }), 2),
    runs: out,
  });
}

// ---- D. install footprint ------------------------------------------------------------

async function size(info) {
  const du = async (p) => Number((await sh('/usr/bin/du', ['-sk', p])).split('\t')[0]) * 1024;
  const stat = (p) => fs.statSync(p).size;
  const tmp = fs.mkdtempSync(path.join(SCRATCH, 'strip-'));
  const stripped = path.join(tmp, 'exe');
  fs.copyFileSync(info.paths.exe, stripped);
  // What an archived (App Store / exported) build ships: symbols stripped.
  await sh('/usr/bin/strip', ['-x', stripped], { optional: true });
  const strippedSize = stat(stripped);
  fs.rmSync(tmp, { recursive: true, force: true });
  const resources = path.join(info.paths.app, 'Contents/Resources');
  let lib = null;
  if (info.paths.source) {
    const gen = path.join(info.paths.source, 'ios/Generated/YtLiteCore.xcframework');
    const slice = fs.existsSync(gen) ? fs.readdirSync(gen).find((d) => d.startsWith('macos')) : null;
    const file = slice ? path.join(gen, slice, 'libyt_lite_ffi.a') : null;
    if (file && fs.existsSync(file)) lib = { path: file.replace(info.paths.source, '<source tree>'), bytes: stat(file), note: 'static archive before linking; the linker keeps only what the app uses' };
  }
  const mb = (b) => Number((b / 2 ** 20).toFixed(2));
  const doc = {
    app_bundle_bytes: await du(info.paths.app),
    executable_bytes: stat(info.paths.exe),
    executable_stripped_bytes: strippedSize,
    resources_bytes: fs.existsSync(resources) ? await du(resources) : 0,
    architectures: await sh('/usr/bin/lipo', ['-archs', info.paths.exe], { optional: true }),
    core_static_lib: lib,
  };
  await writeResult('ytlite-size', {
    subject: publicInfo(info),
    scenario: 'install-size',
    params: { note: 'du -sk of the Release bundle as built (arm64 only; a shipping build is universal, roughly doubling the executable). Rust core and Swift app are one executable.' },
    summary: {
      app_bundle_mb: mb(doc.app_bundle_bytes),
      executable_mb: mb(doc.executable_bytes),
      executable_stripped_mb: mb(doc.executable_stripped_bytes),
      resources_mb: mb(doc.resources_bytes),
    },
    runs: [doc],
  });
  log(`bundle ${mb(doc.app_bundle_bytes)} MB, executable ${mb(doc.executable_bytes)} MB (${mb(doc.executable_stripped_bytes)} MB stripped)`);
}

// ---------------------------------------------------------------------------------------

const args = parseArgs();
const scenario = args.scenario || args._[0];
try {
  const info = await appInfo(findApp());
  if (scenario === 'setup') await setup(info);
  else if (scenario === 'browse') await browse(info, args);
  else if (scenario === 'playback') await playback(info, args);
  else if (scenario === 'size') await size(info);
  else if (scenario === 'check') console.log(JSON.stringify(await accountCheck()));
  else {
    console.error('usage: app.mjs --scenario setup|browse|playback|size [--state cold|warm] [--runs N]');
    process.exit(2);
  }
  process.exit(0);
} catch (e) {
  console.error(`app.mjs: ${e.message}`);
  process.exit(1);
}
