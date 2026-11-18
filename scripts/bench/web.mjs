#!/usr/bin/env node
// web.mjs: youtube.com in a browser, logged out, one fresh browser instance per run.
//
// What it measures (per scenario):
//   browse      results page for "rust programming language": DOMContentLoaded, load, FCP,
//               LCP, first result thumbnails painted; requests and transferred bytes by
//               type, decoded JS bytes and main-thread script time (Chrome only, CDP); then
//               after 30 s idle: memory (phys_footprint of every process of the browser
//               instance, and the tab's renderer alone), CPU-seconds since launch, bytes
//               received by the process tree (nettop).
//   playback    /watch?v=<id> at up to 1080p: codec and resolution played, ads, dropped
//               frames; CPU-seconds, energy and memory of the browser's process tree over
//               60 s of steady playback, with every other process's CPU over the same 60 s.
//   ttff-cold   cold navigation to /watch?v=<id> -> first video frame presented
//               (requestVideoFrameCallback); whether it was an ad; first content frame.
//   ttff-click  from a loaded results page, click the video -> first frame.
//
// How to run:
//   node scripts/bench/web.mjs --browser chrome|webkit --scenario browse [--runs 5] [--state cold|warm]
//   node scripts/bench/web.mjs --browser chrome --scenario playback --video <id> [--runs 3]
//        [--settle 20] [--window 60] [--tag early]   seconds of the video before the window,
//        the window's length, and a suffix for the result file
//   node scripts/bench/web.mjs --browser chrome --scenario ttff-cold --video <id> [--runs 5]
//   node scripts/bench/web.mjs --browser chrome --scenario ttff-click --video <id> [--runs 5]
//   ... --rerun invalid|2,3     redo only the runs not counted (or those numbered) of an
//                               existing result file; the replaced runs stay in it
// --video defaults to what the yt-lite app played (written by app.mjs to $BENCH_SCRATCH:
// video-ids.txt, one id per playback run, so run N here plays what the app's run N played;
// video-id.txt, the first of them, for the time-to-first-frame scenarios).
// Results: docs/benchmarks/data/<browser>-<scenario>.json (or $BENCH_OUT).
//
// It never signs in. A cookie-consent wall gets "Reject all". A bot check / CAPTCHA stops
// the script (exit 3): it does not try to get past one. Ads: time-to-first-frame runs click
// nothing; they report the first frame whatever it shows, and the video's own first frame
// separately if the ads end within a minute. Playback runs press "Skip" when it is offered
// (ad length is not what they measure) and start the window only once the video plays.
//
// A run is recorded but not counted ("invalid") when the browser window was covered or the
// page hidden (nothing is composited then), when an ad ran inside the playback window, or
// when the player stopped. Known limit: Chrome launched for DevTools-protocol control with
// --remote-debugging-port=0 reports navigator.webdriver = true, and youtube.com stops
// playback in such a browser after about 40 s ("Something went wrong. Refresh or try again
// later."). The script does not hide the flag; those Chrome playback runs come out invalid.
// Browse and time-to-first-frame finish well before that. WebKit is not affected.

import fs from 'node:fs';
import path from 'node:path';
import {
  RESULTS_URL, SCRATCH, SEARCH_QUERY, hostBusySeconds, log, now, parseArgs, procTree, procWindow, rerunPlan, runSlots,
  sleep, startNettop, summarize, treeSummary, visibilityProblem, watchUrl, windowVisibility, writeResult,
} from './lib/common.mjs';
import { BOT_WALL, CONSENT, ENSURE_PLAYING, FORCE_1080, PAGE_STATE, PLAYER_INFO, SKIP_BUTTON, clickResult } from './lib/snippets.mjs';

class BotWall extends Error {}

async function makeDriver(browser, opts = {}) {
  if (browser === 'chrome') return (await import('./lib/chrome.mjs')).launchChrome(opts);
  if (browser === 'webkit') return (await import('./lib/webkit.mjs')).launchWebKit(opts);
  throw new Error(`unknown browser ${browser}`);
}

/** evaluate() that survives navigations (the page's context goes away mid-call). */
async function tryEval(driver, snippet) {
  try {
    return await driver.evaluate(snippet);
  } catch {
    return null;
  }
}

/**
 * Polls the page until `done(state)` is truthy. On the way: rejects the consent wall if
 * there is one, and stops on a bot check.
 */
async function waitForPage(driver, done, { timeoutMs = 90000, everyMs = 250, snippet = PAGE_STATE, consent } = {}) {
  const t0 = now();
  let last = null;
  let checked = 0;
  while (now() - t0 < timeoutMs) {
    if (consent && !consent.clicked) {
      const c = await tryEval(driver, CONSENT);
      if (c?.wall) {
        consent.wall = true;
        consent.where = c.where;
        if (c.clicked) {
          consent.clicked = true;
          consent.label = c.label;
          consent.after_ms = Math.round(now() - t0);
          log(`consent wall (${c.where}): clicked "${c.label}"`);
          await sleep(300);
          continue;
        } else if (c.buttons) consent.buttons = c.buttons;
      }
    }
    const s = await tryEval(driver, snippet);
    if (s) {
      last = s;
      if (done(s)) return s;
    }
    if (++checked % 8 === 0) {
      const b = await tryEval(driver, BOT_WALL);
      if (b?.bot) throw new BotWall(`bot check at ${last?.url || '?'}: ${b.error || 'captcha / unusual traffic page'}`);
    }
    await sleep(everyMs);
  }
  const brief = last && { url: last.url, readyState: last.readyState, visibility: last.visibility, load: last.nav?.load, thumbs: last.thumbs, video: last.video && { sources: last.video.sources?.length, done: last.video.done } };
  const hidden = last?.visibility === 'hidden' ? ' (the page is hidden: is the browser window covered or the display asleep?)' : '';
  throw new Error(`timed out after ${timeoutMs} ms${hidden}; last page state: ${JSON.stringify(brief)}`);
}

const ms = (x) => (x == null ? null : Number(x.toFixed(1)));

/**
 * From the probe's per-source first frames: the very first frame, and the video's own
 * (null if ads were still running when the wait was given up).
 */
function firstFrames(video) {
  if (!video?.sources?.length) return null;
  // When the frame was shown: the time the browser expected to display it, if that is on
  // the page's clock (Chrome); WebKit reports it on another clock, so there the time of
  // the frame callback is used (a few ms later than the display).
  for (const x of video.sources) x.at = Math.abs(x.display - x.t) < 250 ? x.display : x.t;
  const any = video.sources[0];
  const content = video.done ? video.sources.find((x) => x.content) || video.sources.at(-1) : null;
  return { any, content, adFirst: content ? any !== content : true, adsBefore: content ? video.sources.indexOf(content) : video.sources.length };
}

/** How long a time-to-first-frame run waits, after the first frame, for ads to end. Nothing is clicked. */
const AD_WAIT_MS = 60000;
function framesSettled() {
  let firstSeen = null;
  return (st) => {
    if (st.video?.done) return true;
    if (st.video?.sources?.length) {
      firstSeen ??= now();
      if (now() - firstSeen > AD_WAIT_MS) return true;
    }
    return false;
  };
}

// ---- A. browse ----------------------------------------------------------------------

async function browseRun(browser, { idleS, profileDir }) {
  const nettop = startNettop(`${browser}-browse`);
  await sleep(1200);
  const tLaunch = now();
  const busy0 = hostBusySeconds();
  const driver = await makeDriver(browser, { profileDir });
  const run = { launch_ms: ms(driver.launchMs), consent: { wall: false, clicked: false } };
  try {
    const tNav = now();
    await driver.navigate(RESULTS_URL);
    const ready = await waitForPage(
      driver,
      (s) => s.url.includes('/results') && s.nav?.load > 0 && s.thumbs?.viewport != null,
      { consent: run.consent },
    );
    const tReady = now();
    run.ready_after_navigate_ms = ms(tReady - tNav);
    run.timing_ms = {
      // all relative to the results document's navigation start
      response_start: ms(ready.nav.responseStart),
      dom_content_loaded: ms(ready.nav.dcl),
      load: ms(ready.nav.load),
      first_contentful_paint: ms(ready.fcp),
      first_thumbnail_painted: ms(ready.thumbs.first),
      viewport_thumbnails_painted: ms(ready.thumbs.viewport),
      fetch_start: ms(ready.nav.fetchStart),
    };
    run.viewport = ready.viewport;
    run.dpr = ready.dpr;
    run.visibility = ready.visibility;
    run.thumbnails_in_viewport = ready.thumbs.inView;
    if (driver.network) {
      run.network_at_ready = driver.network();
      run.main_thread_at_ready = await driver.mainThread();
    }
    log(`ready: dcl ${run.timing_ms.dom_content_loaded} load ${run.timing_ms.load} thumbs ${run.timing_ms.viewport_thumbnails_painted} ms; idling ${idleS} s`);
    await sleep(idleS * 1000);

    const end = await tryEval(driver, PAGE_STATE);
    run.window_visibility = await windowVisibility(driver.pid);
    run.invalid = visibilityProblem(run.window_visibility, end?.visibility === 'hidden' || ready.visibility === 'hidden' ? 'hidden' : 'visible') || undefined;
    run.timing_ms.largest_contentful_paint = ms(end?.lcp?.t);
    run.lcp_element = end?.lcp ? { tag: end.lcp.tag, size: end.lcp.size } : null;
    run.resource_entries = end?.resources ?? null;
    if (driver.network) {
      run.network_at_idle = driver.network();
      run.main_thread_at_idle = await driver.mainThread();
    }
    const tree = await procTree(driver.roots);
    await driver.refreshInfo?.();
    const mainPid = driver.mainRenderer(tree);
    run.after_idle = treeSummary(tree, mainPid);
    run.launch_to_idle_s = ms((now() - tLaunch) / 1000);
    // every process on the machine, launch to idle: shows how quiet it was around this run
    run.machine_busy_cpu_s = Number((hostBusySeconds() - busy0).toFixed(2));
    const bytes = await nettop.stop();
    run.process_tree_network = bytes(tree.processes.map((p) => p.pid));
  } finally {
    await driver.close();
    await nettop.stop();
  }
  return { run, driver };
}

async function browse(browser, args) {
  const runs = Number(args.runs || 1);
  const idleS = Number(args.idle || 30);
  const state = args.state || 'cold';
  const name = `${browser}-browse${state === 'warm' ? '-warm' : ''}`;
  const plan = rerunPlan(name, args);
  const slots = runSlots(plan, runs);
  let meta = plan?.doc.subject ?? null;
  let profileDir;
  if (state === 'warm') {
    // One unmeasured visit fills the profile (consent cookie, HTTP and code caches); every
    // measured run relaunches the browser on that profile.
    if (browser !== 'chrome') throw new Error('--state warm is implemented for chrome only');
    fs.mkdirSync(SCRATCH, { recursive: true });
    profileDir = fs.mkdtempSync(path.join(SCRATCH, 'chrome-warm-profile-'));
    log('priming the warm profile (not measured)');
    const d = await makeDriver(browser, { profileDir });
    try {
      await d.navigate(RESULTS_URL);
      await waitForPage(d, (s) => s.url.includes('/results') && s.nav?.load > 0 && s.thumbs?.viewport != null, { consent: {} });
      await sleep(8000);
    } finally {
      await d.close();
    }
    await sleep(5000);
  }
  let aborted = null;
  for (const [n, i] of slots.todo.entries()) {
    log(`${browser} browse (${state}) run ${i + 1} (${n + 1}/${slots.todo.length})`);
    try {
      const { run, driver } = await browseRun(browser, { idleS, profileDir });
      meta ||= driverMeta(driver);
      slots.put(i, run);
    } catch (e) {
      log(`run failed: ${e.message}`);
      slots.put(i, { error: e.message });
      if (e instanceof BotWall) {
        aborted = e.message;
        break;
      }
    }
    if (n + 1 < slots.todo.length) await sleep(10000);
  }
  const out = slots.out;
  if (profileDir) fs.rmSync(profileDir, { recursive: true, force: true });
  await writeResult(name, {
    subject: meta,
    scenario: 'browse',
    params: { url: RESULTS_URL, query: SEARCH_QUERY, idle_s: idleS, state, window: '1440x900', logged_in: false },
    aborted,
    ...slots.extra(),
    invalid_runs: out.filter((r) => r.invalid).length,
    summary: summarize(out.filter((r) => !r.invalid), (r) => ({
      dom_content_loaded_ms: r.timing_ms.dom_content_loaded,
      load_ms: r.timing_ms.load,
      first_contentful_paint_ms: r.timing_ms.first_contentful_paint,
      largest_contentful_paint_ms: r.timing_ms.largest_contentful_paint,
      first_thumbnail_painted_ms: r.timing_ms.first_thumbnail_painted,
      viewport_thumbnails_painted_ms: r.timing_ms.viewport_thumbnails_painted,
      requests_at_idle: r.network_at_idle?.requests,
      transferred_kb_at_idle: r.network_at_idle ? r.network_at_idle.transferred_bytes / 1024 : undefined,
      script_transferred_kb: r.network_at_idle ? (r.network_at_idle.by_type.script?.transferred ?? 0) / 1024 : undefined,
      script_decoded_kb: r.network_at_idle ? (r.network_at_idle.by_type.script?.decoded ?? 0) / 1024 : undefined,
      main_thread_script_s_at_ready: r.main_thread_at_ready?.script_s,
      main_thread_script_s_at_idle: r.main_thread_at_idle?.script_s,
      main_thread_task_s_at_idle: r.main_thread_at_idle?.task_s,
      memory_all_processes_mb: r.after_idle.footprint_mb,
      memory_tab_renderer_mb: r.after_idle.main_footprint_mb,
      processes: r.after_idle.processes,
      cpu_s_launch_to_idle: r.after_idle.cpu_s,
      energy_j_launch_to_idle: r.after_idle.energy_j,
      process_tree_received_kb: r.process_tree_network.bytes_in / 1024,
      machine_busy_cpu_s: r.machine_busy_cpu_s,
    }), 2),
    runs: out,
  });
  if (aborted) process.exit(3);
}

// ---- B. playback ---------------------------------------------------------------------

/** Loads the watch page and waits until the video itself (not an ad) is playing. */
async function startContent(driver, id, run, { adTimeoutS = 300 } = {}) {
  run.consent = { wall: false, clicked: false };
  run.ads = { seen: false, seconds: 0, skip_clicks: 0 };
  await driver.navigate(watchUrl(id));
  const t0 = now();
  let adSince = null;
  let nudged = false;
  while (true) {
    if (now() - t0 > adTimeoutS * 1000) throw new Error(`content did not start within ${adTimeoutS} s`);
    if (!run.consent.clicked) {
      const c = await tryEval(driver, CONSENT);
      if (c?.wall && c.clicked) {
        Object.assign(run.consent, { wall: true, clicked: true, where: c.where, label: c.label });
        log(`consent wall (${c.where}): clicked "${c.label}"`);
        await sleep(500);
        continue;
      }
    }
    const p = await tryEval(driver, PLAYER_INFO);
    if (p?.player) {
      if (p.ad) {
        if (!run.ads.seen) log('an ad is playing first');
        run.ads.seen = true;
        adSince ??= now();
        // Press "Skip" once it is offered, as a viewer would: the ad's length is not what
        // this scenario measures, and some skippable ads run for many minutes.
        const skip = await tryEval(driver, SKIP_BUTTON);
        if (skip?.offered && driver.clickAt) {
          await driver.clickAt(skip.x, skip.y);
          run.ads.skip_clicks++;
          await sleep(700);
        }
      } else {
        if (adSince != null) {
          run.ads.seconds += (now() - adSince) / 1000;
          adSince = null;
        }
        if (p.error) throw new Error(`player error: ${p.error.replace(/\s+/g, ' ').slice(0, 200)}`);
        if (p.state === 1 && p.currentTime > 0.3 && p.videoId === id) return p;
        if (!nudged && now() - t0 > 15000 && p.paused) {
          nudged = true;
          run.autoplay_needed_nudge = true;
          await tryEval(driver, ENSURE_PLAYING);
        }
      }
    }
    const b = await tryEval(driver, BOT_WALL);
    if (b?.bot) throw new BotWall(`bot check on the watch page: ${b.error || 'captcha / unusual traffic page'}`);
    await sleep(500);
  }
}

async function playbackRun(browser, id, { settleS, windowS }) {
  const driver = await makeDriver(browser);
  const run = {};
  try {
    const first = await startContent(driver, id, run);
    run.ads.seconds = ms(run.ads.seconds);
    run.title = first.title;
    run.duration_s = first.duration;
    run.quality_before_forcing = first.quality;
    run.force = await tryEval(driver, FORCE_1080);
    await tryEval(driver, `(() => { window.__ytb && window.__ytb.stopVideoProbe(); return JSON.stringify(true); })()`); // no per-frame probe work in the window
    log(`content playing (${first.quality}); asked for ${run.force?.asked}; settling ${settleS} s`);
    // A covered window is not painted. The browser was just launched, so it normally is in
    // front; only if something else covers it is it brought forward again.
    if (visibilityProblem(await windowVisibility(driver.pid), first.visibility)) {
      await driver.activate?.();
      run.reactivated = true;
    }
    await sleep(settleS * 1000);
    const visA = await windowVisibility(driver.pid);

    const a = await tryEval(driver, PLAYER_INFO);
    if (a?.error) throw new Error(`player error before the window: ${a.error.replace(/\s+/g, ' ').slice(0, 160)}`);
    const nettop = startNettop(`${browser}-playback`, (await procTree(driver.roots, { footprint: false })).processes.map((p) => p.pid));
    await sleep(2500); // two samples, so processes already running are counted from here
    const cdpA = driver.network ? driver.network() : null;
    const samples = [];
    let stop = false;
    const watcher = (async () => {
      // A light check every 10 s that it is still the video, still playing.
      while (!stop) {
        await sleep(10000);
        if (stop) break;
        const p = await tryEval(driver, PLAYER_INFO);
        if (p?.player) samples.push({ ad: p.ad, state: p.state, t: p.currentTime, h: p.videoHeight, error: p.error ? p.error.replace(/\s+/g, ' ').slice(0, 160) : null });
      }
    })();
    const win = await procWindow(driver.roots, windowS, `${browser} playback`);
    stop = true;
    const b = await tryEval(driver, PLAYER_INFO);
    await watcher;
    const cdpB = driver.network ? driver.network() : null;
    const net = (await nettop.stop())(win.subject.processes.map((p) => p.pid));

    // "1920x1080@60 / 1920x1080@60" (current / optimal) and "av01.0.09M.08 (399) / opus (251)"
    const res = (a?.stats?.resolution || '').match(/(\d+)x(\d+)@(\d+)/);
    run.decoded = {
      codec: (a?.stats?.codecs || '').split('/')[0].trim() || null,
      audio_codec: (a?.stats?.codecs || '').split('/')[1]?.trim() || null,
      width: a?.videoWidth ?? null,
      height: a?.videoHeight ?? null,
      fps: res ? Number(res[3]) : null,
      how: "the player's own statistics (stats for nerds) and the <video> element, at the start of the window",
    };
    run.video_id = id;
    run.playing = {
      video_id: b?.videoId,
      quality: b?.quality,
      // read at the start of the window (the end state is empty if playback stopped)
      video_size: a ? `${a.videoWidth}x${a.videoHeight}` : null,
      video_size_at_end: b ? `${b.videoWidth}x${b.videoHeight}` : null,
      codecs: a?.stats?.codecs ?? null,
      stats_resolution: a?.stats?.resolution ?? null,
      player_element_css_px: b?.elementCss,
      device_pixel_ratio: b?.dpr,
      muted: b?.muted,
      volume: b?.volume,
      visibility: b?.visibility,
    };
    run.window = {
      seconds: win.seconds,
      media_seconds_advanced: a && b ? ms(b.currentTime - a.currentTime) : null,
      frames_presented: a?.frames && b?.frames ? b.frames.total - a.frames.total : null,
      frames_dropped: a?.frames && b?.frames ? b.frames.dropped - a.frames.dropped : null,
      ad_during_window: samples.some((s) => s.ad) || !!b?.ad || !!a?.ad,
      cpu_s: win.subject.cpu_s,
      cpu_pct: win.subject.cpu_pct,
      energy_j: win.subject.energy_j,
      avg_power_w: win.subject.avg_power_w,
      top_power: win.subject.top_power,
      wakeups_per_s: win.subject.wakeups_per_s,
      gpu_utilization_pct: win.gpu_utilization_pct,
      received_bytes_nettop: net.nettop_samples > 10 ? net.bytes_in : null,
      received_bytes_cdp: cdpA && cdpB ? cdpB.transferred_bytes - cdpA.transferred_bytes : null,
      machine: win.host && { ...win.host, other_than_subject_cpu_s: Number((win.host.busy_cpu_s - win.subject.cpu_s).toFixed(2)) },
      processes: win.subject.processes,
      other_processes: win.others,
      ps_ok: win.ps_ok,
      top_samples: win.top_samples,
    };
    // A run only counts if the video itself played, on screen, through the whole window.
    const visB = await windowVisibility(driver.pid);
    run.window.window_visibility = { before: visA, after: visB };
    const hidden = a?.visibility === 'hidden' || b?.visibility === 'hidden' ? 'hidden' : 'visible';
    const vis = visibilityProblem(visA, hidden) || visibilityProblem(visB, hidden);
    const err = b?.error || samples.find((x) => x.error)?.error;
    const advanced = run.window.media_seconds_advanced;
    if (vis) run.invalid = vis;
    else if (err) run.invalid = `the player stopped with an error during the window: ${err.replace(/\s+/g, ' ').slice(0, 160)}`;
    else if (run.window.ad_during_window) run.invalid = 'an ad played inside the window';
    else if (first.isLive) run.invalid = 'the video is a live stream';
    else if (first.duration && first.duration < settleS + windowS + 15) run.invalid = `the video (${Math.round(first.duration)} s) is shorter than the measurement needs`;
    else if (advanced == null || advanced < 0.9 * windowS) run.invalid = `playback advanced only ${advanced} s in a ${windowS} s window`;
    run.window.samples = samples;
    const fp = (p) => p.footprint_tool ?? p.footprint_rusage ?? 0;
    const renderer = [...win.subject.processes].filter((p) => (p.kind || '').includes('--type=renderer') || /WebContent/.test(p.comm + p.path)).sort((x, y) => y.cpu_s - x.cpu_s)[0];
    run.memory_at_end = {
      all_processes_mb: ms(win.subject.processes.reduce((s, p) => s + fp(p), 0) / 2 ** 20),
      tab_renderer_mb: renderer ? ms(fp(renderer) / 2 ** 20) : null,
      source: win.footprint_tool_ok ? 'footprint(1)' : 'proc_pid_rusage',
    };
    log(`window: ${run.window.cpu_s} CPU-s (${run.window.cpu_pct}%), ${run.playing.video_size} ${run.playing.codecs}, dropped ${run.window.frames_dropped}/${run.window.frames_presented}${run.invalid ? `; INVALID: ${run.invalid}` : ''}`);
  } finally {
    await driver.close();
  }
  return { run, driver };
}

/** The id for each playback run: --video, or what the app played in its run of the same number. */
function playbackIds(args, runs) {
  if (!args.video) {
    try {
      const list = fs.readFileSync(path.join(SCRATCH, `video-ids${args.tag ? `-${args.tag}` : ''}.txt`), 'utf8').trim().split('\n');
      const valid = list.filter((x) => /^[\w-]{11}$/.test(x));
      if (valid.length) return Array.from({ length: runs }, (_, i) => (/^[\w-]{11}$/.test(list[i] || '') ? list[i] : valid[0]));
    } catch {}
  }
  return Array(runs).fill(videoId(args));
}

async function playback(browser, args) {
  const name = `${browser}-playback${args.tag ? `-${args.tag}` : ''}`;
  const plan = rerunPlan(name, args);
  const runs = plan ? plan.doc.runs.length : Number(args.runs || 1);
  const ids = playbackIds(args, runs);
  const settleS = Number(args.settle || plan?.doc.params.settle_s || 20);
  const windowS = Number(args.window || plan?.doc.params.window_s || 60);
  const slots = runSlots(plan, runs);
  let meta = plan?.doc.subject ?? null;
  let aborted = null;
  for (const [n, i] of slots.todo.entries()) {
    const id = ids[i];
    log(`${browser} playback run ${i + 1} (${n + 1}/${slots.todo.length}) (${id})`);
    try {
      const { run, driver } = await playbackRun(browser, id, { settleS, windowS });
      meta ||= driverMeta(driver);
      slots.put(i, run);
    } catch (e) {
      log(`run failed: ${e.message}`);
      slots.put(i, { error: e.message, video_id: id });
      if (e instanceof BotWall) {
        aborted = e.message;
        break;
      }
    }
    if (n + 1 < slots.todo.length) await sleep(10000);
  }
  const out = slots.out;
  await writeResult(name, {
    subject: meta,
    scenario: 'playback',
    params: { video_ids: ids, settle_s: settleS, window_s: windowS, asked_quality: 'hd1080', logged_in: false },
    aborted,
    videos: out.map((r) => (r.video_id ? { video_id: r.video_id, duration_s: r.duration_s, title: r.title, decoded: r.decoded } : null)),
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
      memory_all_processes_mb: r.memory_at_end.all_processes_mb,
      memory_tab_renderer_mb: r.memory_at_end.tab_renderer_mb,
      frames_dropped: r.window.frames_dropped,
      frames_presented: r.window.frames_presented,
      received_mb_nettop: r.window.received_bytes_nettop == null ? null : r.window.received_bytes_nettop / 2 ** 20,
      video_height: Number((r.playing.video_size || '').split('x')[1]) || null,
      ad_seconds_before_content: r.ads.seconds,
    }), 2),
    runs: out,
  });
  if (aborted) process.exit(3);
}

// ---- C. time to first frame -----------------------------------------------------------

async function ttffColdRun(browser, id) {
  const driver = await makeDriver(browser);
  const run = { consent: { wall: false, clicked: false } };
  try {
    await driver.navigate(watchUrl(id));
    // Ads are left to play: the first frame may be an ad's, the first content frame comes after.
    const settled = framesSettled();
    const s = await waitForPage(driver, (st) => st.url.includes('/watch') && settled(st), {
      consent: run.consent,
      timeoutMs: 300000,
      everyMs: 200,
    });
    const f = firstFrames(s.video);
    run.timing_ms = {
      // relative to the watch document's navigation start
      response_start: ms(s.nav?.responseStart),
      dom_content_loaded: ms(s.nav?.dcl),
      first_frame: ms(f.any.at),
      first_frame_callback: ms(f.any.t),
      // null: ads were still playing AD_WAIT_MS after the first frame
      first_content_frame: f.content ? ms(f.content.at) : null,
    };
    run.first_frame_was_ad = f.adFirst;
    run.ads_before_content = f.adsBefore;
    run.first_frame = { width: f.any.width, height: f.any.height };
    run.first_content_frame = f.content ? { width: f.content.width, height: f.content.height, media_time: f.content.mediaTime } : null;
    run.video_id = f.any.v;
    run.window_visibility = await windowVisibility(driver.pid);
    run.invalid = visibilityProblem(run.window_visibility, s.visibility) || undefined;
    log(`first frame ${run.timing_ms.first_frame} ms${run.first_frame_was_ad ? ' (ad)' : ''}; first content frame ${run.timing_ms.first_content_frame} ms`);
  } finally {
    await driver.close();
  }
  return { run, driver };
}

async function ttffClickRun(browser, id) {
  const driver = await makeDriver(browser);
  const run = { consent: { wall: false, clicked: false } };
  // Searching for the id lists that video first, so the click plays the same video.
  const url = 'https://www.youtube.com/results?search_query=' + encodeURIComponent(id);
  try {
    await driver.navigate(url);
    await waitForPage(driver, (s) => s.url.includes('/results') && s.nav?.load > 0 && s.thumbs?.first != null, { consent: run.consent });
    await sleep(4000); // let the results page finish settling, as it would be when someone clicks
    let click = null;
    for (let i = 0; i < 20 && !click?.ok; i++) {
      click = await tryEval(driver, clickResult(id));
      if (!click?.ok) await sleep(500);
    }
    if (!click?.ok) throw new Error(`${click?.reason || 'could not click a result'} (${click?.anchors ?? 0} links in the page)`);
    run.clicked = { video_id: click.clicked, exact_match: click.exact, results: click.results };
    const settled = framesSettled();
    const s = await waitForPage(driver, (st) => st.click != null && settled(st), { timeoutMs: 300000, everyMs: 200 });
    const f = firstFrames(s.video);
    run.timing_ms = {
      // relative to the click
      first_frame: ms(f.any.at - s.click),
      first_content_frame: f.content ? ms(f.content.at - s.click) : null,
    };
    run.first_frame_was_ad = f.adFirst;
    run.ads_before_content = f.adsBefore;
    run.first_frame = { width: f.any.width, height: f.any.height };
    run.first_content_frame = f.content ? { width: f.content.width, height: f.content.height, media_time: f.content.mediaTime } : null;
    run.video_id = f.any.v;
    run.window_visibility = await windowVisibility(driver.pid);
    run.invalid = visibilityProblem(run.window_visibility, s.visibility) || undefined;
    log(`click -> first frame ${run.timing_ms.first_frame} ms${run.first_frame_was_ad ? ' (ad)' : ''}; first content frame ${run.timing_ms.first_content_frame} ms`);
  } finally {
    await driver.close();
  }
  return { run, driver };
}

async function ttff(browser, args, kind) {
  const plan = rerunPlan(`${browser}-${kind}`, args);
  const id = args.video ? String(args.video) : plan?.doc.params.video_id || videoId(args);
  const runs = Number(args.runs || 1);
  const slots = runSlots(plan, runs);
  let meta = plan?.doc.subject ?? null;
  let aborted = null;
  for (const [n, i] of slots.todo.entries()) {
    log(`${browser} ${kind} run ${i + 1} (${n + 1}/${slots.todo.length}) (${id})`);
    try {
      const { run, driver } = await (kind === 'ttff-cold' ? ttffColdRun(browser, id) : ttffClickRun(browser, id));
      meta ||= driverMeta(driver);
      slots.put(i, run);
    } catch (e) {
      log(`run failed: ${e.message}`);
      slots.put(i, { error: e.message });
      if (e instanceof BotWall) {
        aborted = e.message;
        break;
      }
    }
    if (n + 1 < slots.todo.length) await sleep(10000);
  }
  const out = slots.out;
  const valid = out.filter((r) => !r.invalid);
  const noAd = valid.filter((r) => r.timing_ms && !r.first_frame_was_ad);
  await writeResult(`${browser}-${kind}`, {
    subject: meta,
    scenario: kind,
    params: {
      video_id: id, logged_in: false,
      from: kind === 'ttff-cold' ? 'navigation start of /watch (fresh browser profile)' : 'click on the result in a loaded results page',
      ads: `left to play, nothing clicked; a run stops waiting for the video's own first frame ${AD_WAIT_MS / 1000} s after the first frame`,
    },
    aborted,
    ...slots.extra(),
    runs_with_ad_first: out.filter((r) => r.first_frame_was_ad).length,
    invalid_runs: out.filter((r) => r.invalid).length,
    summary: {
      ...summarize(valid, (r) => ({
        first_frame_ms: r.timing_ms.first_frame,
        first_content_frame_ms: r.timing_ms.first_content_frame,
        ...(kind === 'ttff-cold' ? { response_start_ms: r.timing_ms.response_start, dom_content_loaded_ms: r.timing_ms.dom_content_loaded } : {}),
      })),
      // Only the runs where no ad came first: the fairest match for a client without ads.
      ...summarize(noAd, (r) => ({ first_content_frame_ms_runs_without_ad: r.timing_ms.first_content_frame })),
    },
    runs: out,
  });
  if (aborted) process.exit(3);
}

// ---------------------------------------------------------------------------------------

function driverMeta(d) {
  return { name: d.name, engine: d.engine, version: d.version, user_agent: d.userAgent, flags: d.flags, notes: d.notes };
}

function videoId(args) {
  if (args.video) return String(args.video);
  try {
    const id = fs.readFileSync(path.join(SCRATCH, 'video-id.txt'), 'utf8').trim();
    if (/^[\w-]{11}$/.test(id)) return id;
  } catch {}
  throw new Error('no --video <id>, and no video-id.txt from the app run (run app.mjs --scenario playback first)');
}

const args = parseArgs();
const browser = args.browser || 'chrome';
const scenario = args.scenario || args._[0];
try {
  if (scenario === 'browse') await browse(browser, args);
  else if (scenario === 'playback') await playback(browser, args);
  else if (scenario === 'ttff-cold' || scenario === 'ttff-click') await ttff(browser, args, scenario);
  else {
    console.error('usage: web.mjs --browser chrome|webkit --scenario browse|playback|ttff-cold|ttff-click [--runs N] [--video ID]');
    process.exit(2);
  }
  process.exit(0);
} catch (e) {
  console.error(`web.mjs: ${e.message}`);
  process.exit(e instanceof BotWall ? 3 : 1);
}
