#!/usr/bin/env node
// app-ttff.mjs: yt-lite's time to first frame, as the sum of its two pipeline stages,
// measured OUTSIDE the app (the app has no instrumentation):
//
//   1. resolve   the Rust resolver turning a video id into an HLS master playlist URL:
//                crates/core/examples/resolve.rs, release build, the time the example
//                prints for the resolve call alone (not process start). It runs as a fresh
//                process each time, so every sample pays a new TLS connection and a new
//                logged-out session (two requests); inside the running app the connection
//                and session are usually already there, so this is the app's slow case.
//   2. avplayer  AVPlayer, set up as the app sets it up, opening that URL until the first
//                video frame is available (avplayer-ttff.swift).
//
// Reported: each stage and their sum, per run. Not included: the app's own UI work between
// the click and the resolver call, and opening the player window.
//
// With --describe it also plays the stream for 30 s once and records what AVPlayer picked
// (variant bitrate, frame size, codec): the app's player cannot be inspected from outside,
// and this is the same player with the same settings on the same stream.
//
// How to run (after build.sh):
//   node scripts/bench/app-ttff.mjs --video <id> [--runs 5] [--describe]
//   node scripts/bench/app-ttff.mjs --rerun invalid|2,3     redo only those runs of the file
// --video defaults to the id the app played ($BENCH_SCRATCH/video-id.txt).
// Results: docs/benchmarks/data/ytlite-ttff.json (or $BENCH_OUT).

import fs from 'node:fs';
import path from 'node:path';
import { SCRATCH, log, parseArgs, rerunPlan, runSlots, sleep, summarize, writeResult } from './lib/common.mjs';
import { AVPLAYER, RESOLVE, avplayer, describe, resolve } from './lib/avplayer.mjs';

const args = parseArgs();
const plan = rerunPlan('ytlite-ttff', args);
let id = args.video || plan?.doc.params.video_id;
if (!id) {
  try {
    id = fs.readFileSync(path.join(SCRATCH, 'video-id.txt'), 'utf8').trim();
  } catch {}
}
if (!id || !/^[\w-]{11}$/.test(id)) {
  console.error('usage: app-ttff.mjs --video <id> [--runs 5] [--describe]');
  process.exit(2);
}
for (const bin of [RESOLVE, AVPLAYER]) {
  if (!fs.existsSync(bin)) {
    console.error(`${bin} missing: run scripts/bench/build.sh resolver helpers`);
    process.exit(2);
  }
}
const runs = Number(args.runs || 1);
const maxHeight = Number(args['max-height'] || 1080);
const slots = runSlots(plan, runs);
let dash = plan?.doc.resolver_best_dash_video ?? null;
for (const [n, i] of slots.todo.entries()) {
  log(`yt-lite ttff run ${i + 1} (${n + 1}/${slots.todo.length}) (${id})`);
  try {
    const r = await resolve(id, maxHeight);
    dash ||= r.dash_video;
    const p = await avplayer(r.hls, maxHeight);
    if (p.error) throw new Error(`AVPlayer: ${p.error}`);
    const run = {
      resolve_ms: Number(r.resolve_ms.toFixed(1)),
      resolve_process_wall_ms: Number(r.process_wall_ms.toFixed(1)),
      avplayer_first_frame_ms: p.first_frame_ms,
      avplayer_ready_for_display_ms: p.ready_for_display_ms ?? null,
      avplayer_ready_to_play_ms: p.ready_to_play_ms ?? null,
      avplayer_playing_ms: p.playing_ms ?? null,
      total_first_frame_ms: Number((r.resolve_ms + p.first_frame_ms).toFixed(1)),
      first_frame_size: p.first_frame_size,
      video_codec: p.video_codec ?? null,
    };
    slots.put(i, run);
    log(`resolve ${run.resolve_ms} ms + AVPlayer ${run.avplayer_first_frame_ms} ms = ${run.total_first_frame_ms} ms (${run.first_frame_size})`);
  } catch (e) {
    log(`run failed: ${e.message}`);
    slots.put(i, { error: e.message });
  }
  if (n + 1 < slots.todo.length) await sleep(5000);
}
let described = plan?.doc.avplayer_plays ?? null;
if (args.describe) {
  log('describing what AVPlayer plays (30 s, not timed)');
  described = await describe(id, maxHeight);
}
const out = slots.out;
await writeResult('ytlite-ttff', {
  subject: { name: 'yt-lite', engine: 'Rust resolver (examples/resolve, release) + AVPlayer (avplayer-ttff.swift)' },
  scenario: 'ttff',
  params: {
    video_id: id,
    max_height: maxHeight,
    measured: 'resolver + AVPlayer startup, outside the app UI; the resolver starts cold (new process, new connection, new logged-out session) every run',
  },
  resolver_best_dash_video: dash,
  avplayer_plays: described,
  ...slots.extra(),
  summary: summarize(out, (r) => ({
    resolve_ms: r.resolve_ms,
    avplayer_first_frame_ms: r.avplayer_first_frame_ms,
    avplayer_ready_for_display_ms: r.avplayer_ready_for_display_ms,
    total_first_frame_ms: r.total_first_frame_ms,
  })),
  runs: out,
});
process.exit(0);
