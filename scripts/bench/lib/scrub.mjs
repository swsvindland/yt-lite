// scrub.mjs: keeps machine-specific and private paths out of the result files, which are
// committed to the repository. Every result goes through it before it is written
// (common.mjs, writeResult); scripts/bench/scrub.mjs applies it to files already written.
//
// What it does to strings anywhere in a result:
//   the scratch directory            -> <scratch>
//   the repository                   -> <repo>
//   other temporary directories      -> <tmp>/…/<file name>
//   the home directory, /Users/<x>   -> ~
// and to process entries (objects with a "path"):
//   executables under the home directory keep only their file name (~/…/<name>)
//   apps of other projects on the machine (in an iOS simulator, iOS apps run on the Mac,
//   Xcode build products) lose their name too: they show how busy the machine was, and
//   what they are called is nobody's business.
// Not run on its own.

import os from 'node:os';

const HOME = os.homedir();

export function makeScrubber({ scratch = '', repo = '' } = {}) {
  const inScratch = (p) => !!scratch && p.startsWith(scratch);
  const otherProject = (p) => {
    if (inScratch(p) || (repo && p.startsWith(repo))) return null;
    if (/\/CoreSimulator\/Devices\//.test(p)) return 'app in an iOS simulator (another project)';
    if (/\/Wrapper\/[^/]+\.app\//.test(p)) return 'iOS app running on the Mac (another project)';
    if (/\/Xcode\/DerivedData\//.test(p) || /\/Build\/Products\//.test(p)) return 'Xcode build product (another project)';
    return null;
  };
  const text = (s) => {
    let out = s;
    if (scratch) out = out.split(scratch).join('<scratch>');
    if (repo) out = out.split(repo).join('<repo>');
    out = out
      .replace(/\/private\/tmp\/[^\s"']*\/([^/\s"']+)/g, '<tmp>/…/$1')
      .replace(/\/private\/var\/folders\/[^\s"']*\/([^/\s"']+)/g, '<tmp>/…/$1');
    out = out.split(`${HOME}/`).join('~/').split(HOME).join('~');
    return out.replace(/\/Users\/[^/\s"']+/g, '~');
  };
  const walk = (v) => {
    if (typeof v === 'string') return text(v);
    if (Array.isArray(v)) return v.map(walk);
    if (v && typeof v === 'object') {
      const label = typeof v.path === 'string' ? otherProject(v.path) : null;
      const o = {};
      for (const [k, x] of Object.entries(v)) {
        if (label && k === 'path') o[k] = `<${label}>`;
        else if (label && (k === 'comm' || k === 'name')) o[k] = label;
        else if (k === 'path' && typeof x === 'string' && x.startsWith(`${HOME}/`) && !inScratch(x) && !(repo && x.startsWith(repo))) {
          o[k] = `~/…/${x.split('/').pop()}`;
        } else o[k] = walk(x);
      }
      return o;
    }
    return v;
  };
  return walk;
}
