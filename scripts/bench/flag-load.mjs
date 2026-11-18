#!/usr/bin/env node
// flag-load.mjs: applies the load rule (lib/common.mjs, loadProblem) to result files that
// are already written. Measures nothing.
//
// Runs are checked against the rule as they are recorded; this script is for results
// recorded before a run could be judged (or to check a directory again): it marks every
// counted run whose recorded 1-minute load average, or whose recorded CPU use by other
// processes, breaks the rule as "invalid" with the reason. It changes nothing else: the
// summary still shows the old medians until the scenario is re-run with `--rerun invalid`,
// which replaces exactly the flagged runs and recomputes it.
//
// How to run:  node scripts/bench/flag-load.mjs [--dir <results dir>] [--dry]

import fs from 'node:fs';
import path from 'node:path';
import { OUT_DIR, loadProblem, parseArgs } from './lib/common.mjs';

const args = parseArgs();
const dir = args.dir || OUT_DIR;
let flagged = 0;
for (const f of fs.readdirSync(dir).filter((x) => x.endsWith('.json')).sort()) {
  const file = path.join(dir, f);
  const doc = JSON.parse(fs.readFileSync(file, 'utf8'));
  let changed = false;
  for (const [i, run] of (doc.runs || []).entries()) {
    if (run.invalid || run.error || run.load_avg_1m == null) continue;
    const why = loadProblem(run, run.load_avg_1m);
    if (!why) continue;
    console.log(`${f} run ${i + 1}: ${why}`);
    flagged++;
    if (!args.dry) {
      run.invalid = why;
      run.flagged_after_the_pass = true;
      changed = true;
    }
  }
  if (changed) {
    doc.invalid_runs = doc.runs.filter((r) => r.invalid).length;
    doc.summary_is_stale = 'runs were flagged after the summary was computed; re-run with --rerun invalid';
    fs.writeFileSync(file, JSON.stringify(doc, null, 2) + '\n');
  }
}
console.log(`${flagged} run(s) flagged${args.dry ? ' (dry: nothing written)' : ''}`);
