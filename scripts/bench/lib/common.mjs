// common.mjs: shared helpers for the desktop benchmark scripts (paths, machine info,
// statistics, result files, process metrics through procstat.py, nettop byte counters).
// Not run on its own; see ../run-all.sh.

import { execFile, execFileSync, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { makeScrubber } from './scrub.mjs';

const execFileP = promisify(execFile);

export const BENCH_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO = path.resolve(BENCH_DIR, '..', '..');
/** Build products, temporary browser profiles, logs. Never inside the repo. */
export const SCRATCH = process.env.BENCH_SCRATCH || path.join(os.tmpdir(), 'yt-lite-bench');
/** Result JSON. Dry runs set BENCH_OUT to somewhere in scratch. */
export const OUT_DIR = process.env.BENCH_OUT || path.join(REPO, 'docs', 'benchmarks', 'data');

export const SEARCH_QUERY = 'rust programming language';
export const RESULTS_URL = 'https://www.youtube.com/results?search_query=' + SEARCH_QUERY.replaceAll(' ', '+');
export const watchUrl = (id) => `https://www.youtube.com/watch?v=${id}`;

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const now = () => performance.now();
export const log = (...a) => console.error(new Date().toISOString().slice(11, 19), ...a);

export function parseArgs(argv = process.argv.slice(2)) {
  const out = { _: [] };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith('--')) {
      const [k, v] = a.slice(2).split('=', 2);
      if (v !== undefined) out[k] = v;
      else if (i + 1 < argv.length && !argv[i + 1].startsWith('--')) out[k] = argv[++i];
      else out[k] = true;
    } else out._.push(a);
  }
  return out;
}

export async function sh(cmd, args = [], opts = {}) {
  try {
    const { stdout } = await execFileP(cmd, args, { maxBuffer: 64 << 20, timeout: 60000, ...opts });
    return stdout.trim();
  } catch (e) {
    if (opts.optional) return null;
    throw e;
  }
}

/** Busy CPU-seconds of all cores since boot (user + nice + system), from the kernel's counters. */
export function hostBusySeconds() {
  let ms = 0;
  for (const c of os.cpus()) ms += c.times.user + c.times.nice + c.times.sys;
  return ms / 1000;
}

/** Performance cores (8 on an M1 Max): more runnable threads than that means contention. */
const PERF_CORES = (() => {
  try {
    return Number(execFileSync('/usr/sbin/sysctl', ['-n', 'hw.perflevel0.logicalcpu']).toString().trim()) || os.cpus().length;
  } catch {
    return os.cpus().length;
  }
})();

let idleRate; // CPU-seconds per second the idle machine used (baseline-idle-before.json)
function idleBaselineRate() {
  if (idleRate !== undefined) return idleRate;
  try {
    const w = JSON.parse(fs.readFileSync(path.join(OUT_DIR, 'baseline-idle-before.json'), 'utf8')).runs[0];
    idleRate = w.host.busy_cpu_s / w.seconds;
  } catch {
    idleRate = null;
  }
  return idleRate;
}

/**
 * The load rule: a run does not count when the machine was busy with something else.
 * Either the 1-minute load average at the end of the run is above the number of
 * performance cores, or (where the run measured it) the processes other than the subject
 * used more than twice the CPU the idle machine used in the "before" baseline.
 */
export function loadProblem(run, load1m = os.loadavg()[0]) {
  if (load1m > PERF_CORES) return `load spike: 1-minute load average ${Number(load1m).toFixed(1)}, above the ${PERF_CORES} performance cores`;
  const base = idleBaselineRate();
  let other = null;
  let secs = null;
  if (run.window?.machine?.other_than_subject_cpu_s != null) {
    other = run.window.machine.other_than_subject_cpu_s;
    secs = run.window.seconds;
  } else if (run.machine_busy_cpu_s != null && run.after_idle) {
    other = run.machine_busy_cpu_s - run.after_idle.cpu_s;
    secs = run.launch_to_idle_s;
  }
  if (base && other != null && secs && other / secs > 2 * base) {
    return `load spike: other processes used ${other.toFixed(0)} CPU-s in ${secs.toFixed(0)} s, more than twice the idle baseline (${base.toFixed(2)} CPU-s per second)`;
  }
  return null;
}

/**
 * `--rerun invalid` or `--rerun 2,3`: which runs of an existing result file to do again
 * (the ones not counted, or the ones numbered), or null for a normal fresh pass. The
 * scripts replace exactly those runs and keep the replaced ones under "superseded_runs".
 */
export function rerunPlan(name, args) {
  if (!args.rerun) return null;
  const file = path.join(OUT_DIR, `${name}.json`);
  const doc = JSON.parse(fs.readFileSync(file, 'utf8'));
  const indexes =
    args.rerun === 'invalid' || args.rerun === true
      ? doc.runs.map((r, i) => (r.invalid || r.error ? i : -1)).filter((i) => i >= 0)
      : String(args.rerun).split(',').map((x) => Number(x) - 1).filter((i) => i >= 0 && i < doc.runs.length);
  return { doc, indexes, superseded: [...(doc.superseded_runs || [])], why: typeof args.why === 'string' ? args.why : null };
}

/** The run loop both kinds of pass share: fresh runs 0..n-1, or the planned re-runs. */
export function runSlots(plan, runs) {
  return {
    out: plan ? [...plan.doc.runs] : [],
    todo: plan ? plan.indexes : Array.from({ length: runs }, (_, i) => i),
    /** Stores run `i`; a replaced run moves to superseded_runs with the reason it was replaced. */
    put(i, run) {
      if (plan && this.out[i]) {
        plan.superseded.push({ run: i + 1, replaced: new Date().toISOString(), why: this.out[i].invalid || this.out[i].error || plan.why || 'asked for', ...this.out[i] });
      }
      const load = Number(os.loadavg()[0].toFixed(2));
      const busy = !run.error && !run.invalid ? loadProblem(run, load) : null;
      this.out[i] = { ...run, ...(busy ? { invalid: busy } : {}), load_avg_1m: load };
    },
    extra: () => (plan ? { superseded_runs: plan.superseded.length ? plan.superseded : undefined, first_written: plan.doc.first_written || plan.doc.written } : {}),
  };
}

/** median / min / max over the numeric samples; nulls are counted, not averaged. */
export function stats(samples, digits = 1) {
  const xs = samples.filter((x) => typeof x === 'number' && Number.isFinite(x)).sort((a, b) => a - b);
  const r = (x) => (x == null ? null : Number(x.toFixed(digits)));
  if (!xs.length) return { n: 0, missing: samples.length, median: null, min: null, max: null, samples };
  const mid = xs.length >> 1;
  const median = xs.length % 2 ? xs[mid] : (xs[mid - 1] + xs[mid]) / 2;
  return {
    n: xs.length,
    missing: samples.length - xs.length,
    median: r(median),
    min: r(xs[0]),
    max: r(xs[xs.length - 1]),
    samples: samples.map((x) => (typeof x === 'number' ? r(x) : null)),
  };
}

/** Summary of `runs` (objects) for the metrics picked by `pick(run) -> {name: number}`. */
export function summarize(runs, pick, digits = 1) {
  const cols = {};
  for (const run of runs) {
    let row = {};
    try {
      row = pick(run) || {};
    } catch {
      row = {};
    }
    for (const [k, v] of Object.entries(row)) (cols[k] ||= []).push(v ?? null);
  }
  return Object.fromEntries(Object.entries(cols).map(([k, v]) => [k, stats(v, digits)]));
}

let machineCache;
export async function machineInfo() {
  if (machineCache) return { ...machineCache, load_avg: os.loadavg().map((x) => Number(x.toFixed(2))) };
  const sysctl = async (k) => sh('/usr/sbin/sysctl', ['-n', k], { optional: true });
  let display = null;
  const sp = await sh('/usr/sbin/system_profiler', ['SPDisplaysDataType', '-json'], { optional: true, timeout: 30000 });
  try {
    display = JSON.parse(sp).SPDisplaysDataType.flatMap((g) =>
      (g.spdisplays_ndrvs || []).map((d) => ({
        name: d._name,
        pixels: d._spdisplays_pixels,
        resolution: d._spdisplays_resolution,
        main: d.spdisplays_main === 'spdisplays_yes',
      })),
    );
  } catch {}
  const batt = await sh('/usr/bin/pmset', ['-g', 'batt'], { optional: true });
  machineCache = {
    model: await sysctl('hw.model'),
    chip: await sysctl('machdep.cpu.brand_string'),
    cores: os.cpus().length,
    memory_gb: Math.round(os.totalmem() / 2 ** 30),
    macos: `${await sh('/usr/bin/sw_vers', ['-productVersion'])} (${await sh('/usr/bin/sw_vers', ['-buildVersion'])})`,
    power_source: batt ? (batt.match(/'(.+?)'/) || [])[1] : null,
    displays: display,
    node: process.version,
    repo_commit: await sh('/usr/bin/git', ['-C', REPO, 'rev-parse', '--short', 'HEAD'], { optional: true }),
    repo_dirty: !!(await sh('/usr/bin/git', ['-C', REPO, 'status', '--porcelain', '--untracked-files=no'], { optional: true })),
  };
  return { ...machineCache, load_avg: os.loadavg().map((x) => Number(x.toFixed(2))) };
}

/** Writes docs/benchmarks/data/<name>.json (or $BENCH_OUT/<name>.json). */
export async function writeResult(name, doc) {
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const file = path.join(OUT_DIR, `${name}.json`);
  // No machine-specific or private paths in the files (lib/scrub.mjs): they are committed.
  const full = makeScrubber({ scratch: SCRATCH, repo: REPO })({
    schema: 'yt-lite-bench/1',
    name,
    official: process.env.BENCH_OFFICIAL === '1',
    written: new Date().toISOString(),
    machine: await machineInfo(),
    ...doc,
  });
  fs.writeFileSync(file, JSON.stringify(full, null, 2) + '\n');
  log(`wrote ${file}`);
  return file;
}

// ---- process metrics (procstat.py) -------------------------------------------------

const PROCSTAT = path.join(BENCH_DIR, 'procstat.py');

async function procstat(args, timeoutMs) {
  const { stdout } = await execFileP('/usr/bin/env', ['python3', PROCSTAT, ...args], {
    maxBuffer: 64 << 20,
    timeout: timeoutMs,
  });
  return JSON.parse(stdout);
}

/** Snapshot of a subject's process tree: CPU-seconds so far, phys_footprint, energy. */
export const procTree = (roots, { footprint = true } = {}) =>
  procstat(['tree', '--roots', roots.join(','), ...(footprint ? ['--footprint'] : [])], 120000);

/** Blocks for `seconds`: the subject's and the whole machine's CPU over that window. */
export const procWindow = (roots, seconds, label = '') =>
  procstat(
    ['window', '--seconds', String(seconds), '--label', label, ...(roots.length ? ['--roots', roots.join(',')] : [])],
    (seconds + 240) * 1000,
  );

/** Trims a `tree` snapshot to what the result files keep. */
export function treeSummary(tree, mainPid = null) {
  const mb = (b) => (b == null ? null : Number((b / 2 ** 20).toFixed(1)));
  const fp = (p) => p.footprint_tool ?? p.footprint ?? 0;
  const main = mainPid != null ? tree.processes.find((p) => p.pid === mainPid) : null;
  return {
    processes: tree.processes.length,
    footprint_mb: mb(tree.processes.reduce((s, p) => s + fp(p), 0)),
    footprint_source: tree.footprint_tool_ok ? 'footprint(1)' : 'proc_pid_rusage',
    main_footprint_mb: main ? mb(fp(main)) : null,
    cpu_s: Number((tree.total_cpu_s + tree.reaped_children_cpu_s).toFixed(3)),
    cpu_s_live_processes: Number(tree.total_cpu_s.toFixed(3)),
    energy_j: Number(tree.total_energy_j.toFixed(2)),
    by_process: tree.processes.map((p) => ({
      pid: p.pid,
      name: (p.path || '').split('/').pop() || p.comm,
      kind: p.kind,
      via: p.via,
      footprint_mb: mb(fp(p)),
      cpu_s: Number((p.cpu_s ?? 0).toFixed(3)),
    })),
  };
}

// ---- network bytes per process (nettop) --------------------------------------------

/**
 * Starts `nettop` logging every process's byte counters once a second. `stop()` returns
 * `bytes(pids)`: bytes received and sent by those pids while nettop was running. A process
 * that was already there when logging began (`existingPids`, or anything in nettop's first
 * sample) is counted from its first sample; one that started later is counted from zero. Counters are summed as growth between samples, so
 * a connection closing (its bytes leaving nettop's total) never subtracts.
 */
export function startNettop(tag, existingPids = []) {
  fs.mkdirSync(SCRATCH, { recursive: true });
  const file = path.join(SCRATCH, `nettop-${tag}-${process.pid}-${Date.now()}.csv`);
  const out = fs.openSync(file, 'w');
  // stdin must be an open pipe: with /dev/null nettop spins a whole core reading EOF.
  const child = spawn('/usr/bin/nettop', ['-P', '-x', '-L', '0', '-s', '1', '-J', 'bytes_in,bytes_out'], {
    stdio: ['pipe', out, 'ignore'],
  });
  let result = null;
  return {
    /** Stops nettop; safe to call more than once. */
    async stop() {
      if (result) return result;
      child.kill('SIGTERM');
      await sleep(200);
      try {
        fs.closeSync(out);
      } catch {}
      let text = '';
      try {
        text = fs.readFileSync(file, 'utf8');
        fs.unlinkSync(file);
      } catch {}
      const procs = new Map(); // pid -> {name, in, out, prevIn, prevOut}
      let block = -1;
      for (const line of text.split('\n')) {
        if (line.startsWith(',bytes_in')) {
          block++;
          continue;
        }
        const m = line.match(/^(.*)\.(\d+),(\d+),(\d+),/);
        if (!m) continue;
        const pid = Number(m[2]);
        const [i, o] = [Number(m[3]), Number(m[4])];
        let p = procs.get(pid);
        if (!p) {
          // Present from the start (in nettop's first sample, or named by the caller as
          // already running): its counters so far are not ours to count.
          const old = block <= 0 || existingPids.includes(pid);
          p = { name: m[1], in: old ? 0 : i, out: old ? 0 : o, prevIn: i, prevOut: o };
          procs.set(pid, p);
          continue;
        }
        if (i > p.prevIn) p.in += i - p.prevIn;
        if (o > p.prevOut) p.out += o - p.prevOut;
        p.prevIn = i;
        p.prevOut = o;
      }
      result = (pids) => {
        const rows = pids.filter((p) => procs.has(p)).map((p) => ({ pid: p, name: procs.get(p).name, in: procs.get(p).in, out: procs.get(p).out }));
        return {
          bytes_in: rows.reduce((s, r) => s + r.in, 0),
          bytes_out: rows.reduce((s, r) => s + r.out, 0),
          by_process: rows.filter((r) => r.in + r.out > 0),
          nettop_samples: block + 1,
        };
      };
      return result;
    },
  };
}

/**
 * How much of a process's windows is really on screen (winlist.swift): a covered window is
 * not composited, so a run measured behind another window does not count.
 */
export async function windowVisibility(pid) {
  try {
    const w = JSON.parse(await sh(path.join(SCRATCH, 'bin', 'winlist'), [String(pid)], { timeout: 10000 }));
    const wins = w.windows || [];
    return {
      windows: wins.map((x) => ({ size: `${x.width}x${x.height}`, visible_fraction: Number(x.visible_fraction.toFixed(2)), covered_by: x.covered_by })),
      min_visible_fraction: wins.length ? Math.min(...wins.map((x) => x.visible_fraction)) : null,
      // the frontmost (first listed) window of the process: the player, when there is one
      front_window_visible_fraction: wins.length ? wins[0].visible_fraction : null,
      frontmost_app: w.frontmost_app,
      screen_locked: w.screen_locked,
      display_asleep: w.display_asleep,
    };
  } catch {
    return null;
  }
}

/** Why a run measured with this visibility does not count, or null. */
export function visibilityProblem(v, pageVisibility) {
  if (pageVisibility === 'hidden') return 'the page was hidden (browser window covered or minimized)';
  if (!v) return null; // could not tell
  if (v.screen_locked) return 'the screen was locked';
  if (v.display_asleep) return 'the display was asleep';
  if (v.front_window_visible_fraction != null && v.front_window_visible_fraction < 0.9) {
    const w = v.windows[0];
    return `the window was only ${Math.round(w.visible_fraction * 100)}% visible (covered by ${w.covered_by.join(', ') || 'another window'})`;
  }
  return null;
}

/** Kills a process and waits for it to go. */
export async function killAndWait(pid, signal = 'SIGTERM', waitMs = 8000) {
  const alive = () => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  if (!alive()) return;
  try {
    process.kill(pid, signal);
  } catch {}
  const t0 = now();
  while (alive() && now() - t0 < waitMs) await sleep(100);
  if (alive()) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {}
    await sleep(300);
  }
}
