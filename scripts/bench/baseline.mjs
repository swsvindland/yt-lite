#!/usr/bin/env node
// baseline.mjs: the machine with nothing playing, for the same 60 s window the playback
// scenarios use.
//
// What it measures: busy CPU-seconds of all cores, the CPU time of every process that used
// any (WindowServer, coreaudiod, kernel_task, whatever else is running), GPU utilization,
// and `top`'s power column. The playback results list the same daemons during playback;
// the difference to this baseline is what playing a video adds outside the subject's own
// processes. It also shows how quiet the machine was: a busy baseline means the pass is
// not trustworthy.
//
// How to run:  node scripts/bench/baseline.mjs [--label before] [--seconds 60]
// Results: docs/benchmarks/data/baseline-idle-<label>.json (or $BENCH_OUT).

import { log, parseArgs, procWindow, writeResult } from './lib/common.mjs';

const args = parseArgs();
const seconds = Number(args.seconds || 60);
const label = String(args.label || 'before');
log(`idle baseline (${label}): ${seconds} s, nothing launched`);
const win = await procWindow([], seconds, `idle baseline ${label}`);
await writeResult(`baseline-idle-${label}`, {
  subject: { name: 'machine', engine: 'no benchmark subject running' },
  scenario: 'idle-baseline',
  params: { seconds },
  summary: {
    machine_busy_cpu_s: win.host?.busy_cpu_s ?? null,
    machine_busy_pct_of_one_core: win.host?.busy_pct_of_one_core ?? null,
    gpu_utilization_pct: win.gpu_utilization_pct?.mean ?? null,
    processes: win.process_count,
  },
  runs: [win],
});
log(`machine busy: ${win.host?.busy_cpu_s} CPU-s in ${win.seconds} s (${win.host?.busy_pct_of_one_core}% of one core), ${win.process_count} processes`);
process.exit(0);
