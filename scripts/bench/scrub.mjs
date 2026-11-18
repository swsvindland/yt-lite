#!/usr/bin/env node
// scrub.mjs: rewrites result files that are already written so that no machine-specific or
// private path is left in them (lib/scrub.mjs has the rules). Measures nothing; numbers,
// run order and flags are untouched. New results are scrubbed as they are written, so this
// is only for files from before that, or as a check.
//
// How to run:  node scripts/bench/scrub.mjs [--dir <results dir>] [--check]
// --check writes nothing and exits 1 if a file still holds a home or temporary path.

import fs from 'node:fs';
import path from 'node:path';
import { OUT_DIR, REPO, SCRATCH, parseArgs } from './lib/common.mjs';
import { makeScrubber } from './lib/scrub.mjs';

const args = parseArgs();
const dir = args.dir || OUT_DIR;
const scrub = makeScrubber({ scratch: SCRATCH, repo: REPO });
const leak = /\/Users\/|\/private\/tmp|\/private\/var\/folders/;
let note = null;
try {
  note = fs.readFileSync(path.join(SCRATCH, 'app-source-note.txt'), 'utf8').trim();
} catch {}
let bad = 0;
for (const f of fs.readdirSync(dir).filter((x) => x.endsWith('.json')).sort()) {
  const file = path.join(dir, f);
  const before = fs.readFileSync(file, 'utf8');
  const doc = scrub(JSON.parse(before));
  // Files written before the app's subject stopped carrying paths.
  if (doc.subject?.bundle_id) {
    delete doc.subject.exe;
    delete doc.subject.app;
    if (note && /^<tmp>|^<scratch>|^<repo>|^\//.test(doc.subject.built_from || '/')) doc.subject.built_from = note;
  }
  const after = JSON.stringify(doc, null, 2) + '\n';
  const left = (after.match(new RegExp(leak.source, 'g')) || []).length;
  if (args.check) {
    const now = (before.match(new RegExp(leak.source, 'g')) || []).length;
    if (now) {
      bad++;
      console.log(`${f}: ${now} path(s) to scrub`);
    }
    continue;
  }
  if (after !== before) fs.writeFileSync(file, after);
  console.log(`${f}: ${after !== before ? 'scrubbed' : 'clean'}${left ? `, ${left} path(s) LEFT` : ''}`);
  if (left) bad++;
}
process.exit(bad ? 1 : 0);
