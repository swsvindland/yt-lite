#!/usr/bin/env node
// report.mjs: prints what the result files hold, side by side. Measures nothing.
//
// For every docs/benchmarks/data/*.json (or $BENCH_OUT): the median and the min..max of
// each summary metric with the number of runs, which runs failed or were flagged (an ad
// during the playback window, a covered window, a busy machine), and for playback the CPU
// that other processes used during the window next to the idle baseline.
//
// How to run:  node scripts/bench/report.mjs [--dir <results dir>]

import fs from 'node:fs';
import path from 'node:path';
import { OUT_DIR, parseArgs } from './lib/common.mjs';

const args = parseArgs();
const dir = args.dir || OUT_DIR;
const files = fs.existsSync(dir) ? fs.readdirSync(dir).filter((f) => f.endsWith('.json')).sort() : [];
if (!files.length) {
  console.log(`no results in ${dir}`);
  process.exit(0);
}
const docs = Object.fromEntries(files.map((f) => [f.replace(/\.json$/, ''), JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'))]));
const fmt = (s) => (s && s.n ? `${s.median}  [${s.min} .. ${s.max}]  n=${s.n}${s.missing ? ` (+${s.missing} missing)` : ''}` : 'n/a');

const first = Object.values(docs)[0];
console.log(`results in ${dir}`);
console.log(`machine: ${first.machine.chip}, ${first.machine.memory_gb} GB, macOS ${first.machine.macos}, ${first.machine.power_source}`);
console.log(`official pass: ${Object.values(docs).every((d) => d.official) ? 'yes' : 'NO (dry run or mixed)'}`);

for (const [name, d] of Object.entries(docs)) {
  console.log(`\n## ${name}   ${d.subject?.version ?? ''}   written ${d.written}   load avg ${d.machine.load_avg?.[0]}`);
  if (d.aborted) console.log(`   ABORTED: ${d.aborted}`);
  for (const [k, s] of Object.entries(d.summary || {})) {
    console.log(`   ${k.padEnd(42)} ${typeof s === 'object' && s !== null ? fmt(s) : s}`);
  }
  const flags = [];
  (d.runs || []).forEach((r, i) => {
    if (r.error) flags.push(`run ${i + 1} failed: ${r.error.slice(0, 160)}`);
    if (r.invalid) flags.push(`run ${i + 1} NOT COUNTED: ${r.invalid}`);
    if (r.window?.ad_during_window) flags.push(`run ${i + 1}: an ad played inside the measured window`);
    if (r.first_frame_was_ad) flags.push(`run ${i + 1}: the first frame was an ad`);
    if (r.ads?.seen) flags.push(`run ${i + 1}: ad before the video (${r.ads.seconds} s${r.ads.skipped ? ', skipped' : ''})`);
    if (r.consent?.wall) flags.push(`run ${i + 1}: cookie-consent wall (${r.consent.clicked ? 'rejected' : 'NOT handled'})`);
    if (r.window && r.window.ps_ok === false) flags.push(`run ${i + 1}: ps stalled, other users' processes (WindowServer, coreaudiod) not itemized`);
    if (r.window && r.window.top_samples === 0) flags.push(`run ${i + 1}: top produced no samples (no "power" column)`);
  });
  if (d.scenario === 'playback') {
    for (const [i, r] of (d.runs || []).entries()) {
      if (!r.window) continue;
      const p = r.playing || {};
      const dec = r.decoded && !r.decoded.error ? `${r.decoded.codec} ${r.decoded.width}x${r.decoded.height}@${r.decoded.fps}` : '(decoded: unknown)';
      console.log(`   run ${i + 1}: ${r.video_id ?? p.video_id ?? ''} (${Math.round(r.duration_s ?? 0)} s) ${dec} shown at ${JSON.stringify(p.player_element_css_px ?? p.windows ?? '')}: ${r.window.cpu_s} CPU-s (${r.window.cpu_pct}%)${r.invalid ? ' NOT COUNTED' : ''}`);
      const others = (r.window.other_processes || []).slice(0, 8).map((o) => `${(o.path || o.comm).split('/').pop()} ${o.cpu_s}s`).join(', ');
      console.log(`          machine busy ${r.window.machine?.busy_cpu_s} CPU-s; other processes: ${others}`);
    }
  }
  if (d.scenario === 'idle-baseline') {
    const w = d.runs[0];
    const others = (w.others || []).slice(0, 10).map((o) => `${(o.path || o.comm).split('/').pop()} ${o.cpu_s}s`).join(', ');
    console.log(`   busiest processes: ${others}`);
    if (w.ps_ok === false) flags.push("ps stalled: other users' processes not itemized");
  }
  if (d.superseded_runs?.length) for (const r of d.superseded_runs) flags.push(`run ${r.run} was re-run (${r.why}); the replaced run is kept under superseded_runs`);
  for (const f of flags) console.log(`   ! ${f}`);
}
