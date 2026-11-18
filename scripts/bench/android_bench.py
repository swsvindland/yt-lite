#!/usr/bin/env python3
"""android_bench.py: the measuring half of scripts/bench/android.sh (read its header first).

Drives one Android device or emulator over adb only (no root, no instrumentation, nothing
installed on the device) and writes one JSON file per package: android-<name>.json.

    android_bench.py [--dry] [--start-runs N] [--load-runs N] [--only a,b] [package ...]

Scenarios (the letters are the ones the write-up uses):
  footprint   A  APK size(s) on the device, code / data / cache sizes (dumpsys diskstats)
  start       B  cold start: am force-stop, am start -W (TotalTime, WaitTime), N runs,
                 the packages taking turns
  load        C/D/E/F  one session per run and package:
                 cold start, 30 s idle      -> memory (C i), network (E)
                 search results             -> memory (C ii), network (E)
                 scripted flings            -> frame stats from dumpsys gfxinfo (D)
                 60 s of the same video     -> memory (C iii), network (E), CPU (F)
              plus 60 s of the idle device before and after, for F.

The search and playback steps need to know how to drive the app, so they only run for the
two packages this file has a driver for (yt-lite and YouTube); any other package gets
footprint, start and the idle part of load.
"""

import argparse
import datetime
import json
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

BENCH_DIR = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(BENCH_DIR, '..', '..'))
SCRATCH = os.environ.get('BENCH_SCRATCH') or os.path.join(os.environ.get('TMPDIR', '/tmp'), 'yt-lite-bench')
OFFICIAL = os.environ.get('BENCH_OFFICIAL') == '1'
OUT_DIR = os.environ.get('BENCH_OUT') or os.path.join(REPO, 'docs', 'benchmarks', 'data')

YTLITE = 'local.ytlite.android'
YOUTUBE = 'com.google.android.youtube'
SEARCH_QUERY = os.environ.get('BENCH_QUERY', 'rust programming language')
# The video both apps play. It is in the search results above, so yt-lite opens it from
# there; YouTube gets it as a watch link.
VIDEO_ID = os.environ.get('BENCH_VIDEO', '5C_HPTJg5ek')
VIDEO_TITLE = os.environ.get('BENCH_VIDEO_TITLE', 'Rust in 100 Seconds')

IDLE_SECONDS = 30          # C i: memory this long after a cold start
SETTLE_SECONDS = 10        # after search results appear, before measuring
WINDOW_SECONDS = 60        # playback and idle-baseline windows
WINDOW_FROM_MS = 25_000    # the playback window starts once the video is this far in
FLINGS_DOWN, FLINGS_UP = 5, 3  # 1000 px in 300 ms each: yt-lite's result list is one page long
CLK_TCK = 100              # checked against getconf on the device
# A cold-start run or a session taken while the Mac's 1-minute load average is above this
# is kept in the file but not counted, and repeated once. Fixed before the official pass.
HOST_LOAD_LIMIT = float(os.environ.get('BENCH_HOST_LOAD_LIMIT', 8))

ADB = os.environ.get('ADB') or os.path.join(
    os.environ.get('ANDROID_HOME') or os.environ.get('ANDROID_SDK_ROOT')
    or os.path.expanduser('~/Library/Android/sdk'), 'platform-tools', 'adb')
SERIAL = os.environ.get('ANDROID_SERIAL')


def log(*a):
    print(datetime.datetime.now().strftime('%H:%M:%S'), *a, file=sys.stderr, flush=True)


# ---- adb ---------------------------------------------------------------------------------

def adb(args, timeout=60, binary=False):
    cmd = [ADB] + (['-s', SERIAL] if SERIAL else []) + list(args)
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        log('adb timed out:', ' '.join(args)[:120])
        return b'' if binary else ''
    return p.stdout if binary else p.stdout.decode('utf-8', 'replace')


def sh(command, timeout=60):
    """Runs `command` in the device's shell."""
    return adb(['shell', command], timeout=timeout)


def tap(x, y):
    sh(f'input tap {int(x)} {int(y)}')


def swipe(x1, y1, x2, y2, ms):
    sh(f'input swipe {int(x1)} {int(y1)} {int(x2)} {int(y2)} {int(ms)}')


def key(code):
    sh(f'input keyevent {code}')


def type_slowly(text):
    """One character per `input` call: Compose text fields drop or double fast key events."""
    for c in text:
        if c == ' ':
            key(62)
        else:
            sh("input text '%s'" % c.replace("'", "'\\''"))
        time.sleep(0.15)


def screenshot(raw_dir, name):
    data = adb(['exec-out', 'screencap', '-p'], timeout=30, binary=True)
    path = os.path.join(raw_dir, name + '.png')
    if data:
        with open(path, 'wb') as f:
            f.write(data)
    return path if data else None


class Node:
    def __init__(self, e):
        self.text = e.get('text') or ''
        self.desc = e.get('content-desc') or ''
        self.cls = (e.get('class') or '').split('.')[-1]
        self.pkg = e.get('package') or ''
        m = re.match(r'\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]', e.get('bounds') or '')
        self.x1, self.y1, self.x2, self.y2 = (int(g) for g in m.groups()) if m else (0, 0, 0, 0)

    @property
    def center(self):
        return (self.x1 + self.x2) // 2, (self.y1 + self.y2) // 2


def ui_dump():
    """The accessibility tree of the window on screen, or [] when uiautomator gives up (it
    waits for the UI to go idle, which a spinner or a playing video can prevent)."""
    out = sh('timeout 30 uiautomator dump /sdcard/bench-ui.xml >/dev/null 2>&1; cat /sdcard/bench-ui.xml 2>/dev/null; '
             'rm -f /sdcard/bench-ui.xml', timeout=50)
    try:
        return [Node(e) for e in ET.fromstring(out).iter('node')]
    except ET.ParseError:
        return []


def ui_texts(nodes, limit=14):
    seen = []
    for n in nodes:
        t = (n.text or n.desc).strip().replace('\n', ' ')
        if t and t not in seen:
            seen.append(t[:90])
    return seen[:limit]


# A screen that would need an account, an update or an agreement. The harness never answers
# one: the step is abandoned and the text recorded.
WALL = re.compile(r'(sign in to (continue|confirm|watch)|update (youtube|required|to continue)|'
                  r'before you continue|accept all|not a bot|terms of service|verify (it.s|your age))', re.I)


def find_wall(nodes):
    for n in nodes:
        for s in (n.text, n.desc):
            if s and WALL.search(s):
                return s[:160]
    return None


# ---- the host ------------------------------------------------------------------------------

def host(cmd):
    try:
        return subprocess.run(cmd, capture_output=True, timeout=20).stdout.decode().strip()
    except Exception:
        return None


def machine_info():
    """The Mac the emulator runs on, with the same keys as the desktop scripts' `machine`."""
    batt = host(['/usr/bin/pmset', '-g', 'batt']) or ''
    m = re.search(r"'(.+?)'", batt)
    mem = host(['/usr/sbin/sysctl', '-n', 'hw.memsize'])
    return {
        'model': host(['/usr/sbin/sysctl', '-n', 'hw.model']),
        'chip': host(['/usr/sbin/sysctl', '-n', 'machdep.cpu.brand_string']),
        'cores': os.cpu_count(),
        'memory_gb': round(int(mem) / 2 ** 30) if mem else None,
        'macos': f"{host(['/usr/bin/sw_vers', '-productVersion'])} ({host(['/usr/bin/sw_vers', '-buildVersion'])})",
        'power_source': m.group(1) if m else None,
        'load_avg': [round(x, 2) for x in os.getloadavg()],
        'repo_commit': host(['/usr/bin/git', '-C', REPO, 'rev-parse', '--short', 'HEAD']),
        'repo_dirty': bool(host(['/usr/bin/git', '-C', REPO, 'status', '--porcelain', '--untracked-files=no'])),
    }


def host_load():
    return round(os.getloadavg()[0], 2)


def wait_for_host(timeout=300):
    """Before a run: when the Mac is busier than the limit, waits up to five minutes for it
    to calm down (the run is still judged by the load recorded with it). Seconds waited."""
    t0 = time.time()
    while host_load() > HOST_LOAD_LIMIT and time.time() - t0 < timeout:
        time.sleep(15)
    return round(time.time() - t0)


def loads():
    """Host and device load averages, recorded with every sample: a busy host shows up here."""
    guest = sh('cat /proc/loadavg').split()
    return {'host': round(os.getloadavg()[0], 2), 'device': float(guest[0]) if guest else None}


def stats(samples, digits=1):
    """median / min / max, like the desktop scripts' stats(): nulls are counted, not averaged."""
    xs = sorted(x for x in samples if isinstance(x, (int, float)) and not isinstance(x, bool))
    r = lambda x: None if x is None else round(x, digits)
    if not xs:
        return {'n': 0, 'missing': len(samples), 'median': None, 'min': None, 'max': None, 'samples': samples}
    mid = len(xs) // 2
    median = xs[mid] if len(xs) % 2 else (xs[mid - 1] + xs[mid]) / 2
    return {'n': len(xs), 'missing': len(samples) - len(xs), 'median': r(median), 'min': r(xs[0]),
            'max': r(xs[-1]), 'samples': [r(x) if isinstance(x, (int, float)) else None for x in samples]}


# ---- the device ----------------------------------------------------------------------------

def getprop(name):
    return sh(f'getprop {name}').strip()


def device_info():
    avd = getprop('ro.boot.qemu.avd_name')
    info = {
        'serial': SERIAL,
        'emulator': getprop('ro.boot.qemu') == '1' or getprop('ro.kernel.qemu') == '1',
        'avd': avd or None,
        'model': getprop('ro.product.model'),
        'android': getprop('ro.build.version.release'),
        'sdk': getprop('ro.build.version.sdk'),
        'build': getprop('ro.build.fingerprint'),
        'abi': getprop('ro.product.cpu.abi'),
        'cores': int(sh('nproc').strip() or 0),
        'memory_kb': int((re.search(r'MemTotal:\s+(\d+)', sh('cat /proc/meminfo')) or [0, 0])[1]),
        'display': sh('wm size').strip().replace('Physical size: ', ''),
        'density': sh('wm density').strip().replace('Physical density: ', ''),
        'night_mode': sh('cmd uimode night').strip(),
        'clk_tck': int(sh('getconf CLK_TCK').strip() or 0),
    }
    if avd:
        # What the emulator was given, from the AVD's config (host side).
        cfg = os.path.expanduser(f'~/.android/avd/{avd}.avd/config.ini')
        if os.path.exists(cfg):
            keep = ('hw.cpu.ncore', 'hw.ramSize', 'hw.gpu.mode', 'hw.gpu.enabled', 'image.sysdir.1', 'hw.device.name')
            with open(cfg) as f:
                info['avd_config'] = dict(l.strip().split('=', 1) for l in f if l.split('=')[0].strip() in keep)
        emu = os.path.join(os.path.dirname(os.path.dirname(ADB)), 'emulator', 'emulator')
        v = host([emu, '-version']) or ''
        info['emulator_version'] = (re.search(r'version ([\d.]+)', v) or [None, None])[1]
    return info


def processes():
    """pid -> (uid, name) for every process."""
    table = {}
    for line in sh('ps -A -o PID,UID,NAME').splitlines()[1:]:
        p = line.split(None, 2)
        if len(p) == 3 and p[0].isdigit():
            table[int(p[0])] = (int(p[1]) if p[1].isdigit() else -1, p[2].strip())
    return table


def package_info(pkg):
    dump = sh(f'dumpsys package {pkg}')
    one = lambda rx: (re.search(rx, dump) or [None, None])[1]
    apks = []
    for line in sh(f'pm path {pkg}').splitlines():
        path = line.replace('package:', '').strip()
        if path:
            size = sh(f"stat -c %s '{path}'").strip()
            apks.append({'path': path, 'bytes': int(size) if size.isdigit() else None})
    launcher = sh(f'cmd package resolve-activity --brief -c android.intent.category.LAUNCHER {pkg}').strip().splitlines()
    flags = one(r'pkgFlags=\[ ?(.*?) ?\]') or ''
    art = sh(f'pm art dump {pkg}')
    return {
        'package': pkg,
        'version': one(r'versionName=(\S+)'),
        'version_code': one(r'versionCode=(\d+)'),
        'uid': int(one(r'appId=(\d+)') or one(r'userId=(\d+)') or -1),
        'system_app': 'SYSTEM' in flags.split(),
        'debuggable': 'DEBUGGABLE' in flags.split(),
        'first_install': one(r'firstInstallTime=(.+)'),
        'last_update': one(r'lastUpdateTime=(.+)'),
        'installer': (lambda v: None if v in (None, 'null') else v)(one(r'installerPackageName=(\S+)')),
        'launcher': launcher[-1] if launcher and '/' in launcher[-1] else None,
        'apks': apks,
        'apk_bytes': sum(a['bytes'] or 0 for a in apks),
        # How ART runs the code: "verify" means interpreted + JIT, nothing compiled ahead.
        'dexopt': [{'status': a, 'reason': b} for a, b in re.findall(r'\[status=([^\]]+)\] \[reason=([^\]]+)\]', art)[:1]],
    }


def prepare(notes):
    """The same starting state for every pass. restore() undoes the battery and rotation
    changes; the other settings stay (they only matter to this script)."""
    sh('input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; svc power stayon true')
    sh('settings put system accelerometer_rotation 0; settings put system user_rotation 0')
    # The hardware keyboard types the query; without this the on-screen keyboard covers the results.
    sh('settings put secure show_ime_with_hard_keyboard 0')
    # Skip the one-time "Viewing full screen" hint over the first full-screen video.
    sh('settings put secure immersive_mode_confirmations confirmed')
    # Report "on battery, discharging", so nothing that waits for a charger starts in the
    # middle of a window: yt-lite's smart downloads (on by default: charging + Wi-Fi, every
    # 3 hours, up to 5 GB), Play services' jobs. Unplugging alone is not enough: WorkManager
    # reads the battery *status*, and a first version of this script that left it at
    # "charging" had yt-lite fetch 1.4 GB of smart downloads during a trial session.
    sh('dumpsys battery unplug; dumpsys battery set status 3')
    battery = ' '.join(re.findall(r'(?:AC powered|USB powered|status): \S+', sh('dumpsys battery')))
    notes.append('device set to "on battery, discharging" (dumpsys battery unplug; set status 3) so charging-only '
                 'background work cannot start during a window: yt-lite\'s smart downloads (on by default, charging + '
                 'Wi-Fi, up to 5 GB) and Play services jobs. That background work is therefore not measured. '
                 f'Battery as the device reported it: {battery}')
    key(3)


def restore(subjects=()):
    # The packages are stopped before the charger "comes back", or yt-lite would start its
    # smart downloads right then.
    for info in subjects:
        sh(f"am force-stop {info['package']}")
    sh('dumpsys battery reset; settings put system user_rotation 0')
    key(3)


def wait_quiet(limit=2.0, timeout=180):
    """Waits for the device's 1-minute load average to drop (just booted, or a job running)."""
    t0 = time.time()
    while True:
        load = loads()['device']
        if load is None or load < limit or time.time() - t0 > timeout:
            return {'device_load': load, 'waited_s': round(time.time() - t0)}
        time.sleep(10)


# ---- measurements --------------------------------------------------------------------------

def diskstats_sizes(subjects):
    """Code / data / cache per package from dumpsys diskstats. Its per-package numbers are a
    cache that a system job (DiskStatsLoggingService) fills, and that job only does its work
    while the device says it is charging: so the packages are stopped (yt-lite must not see
    a charger, see prepare), the battery is put back for a moment and the job is forced."""
    for info in subjects:
        sh(f"am force-stop {info['package']}")
    sh('dumpsys battery reset')
    time.sleep(5)
    sh('cmd jobscheduler run -f android 1145656139')  # DiskStatsLoggingService
    time.sleep(12)
    text = sh('dumpsys diskstats')
    sh('dumpsys battery unplug; dumpsys battery set status 3')
    arrays = {k: json.loads(v) for k, v in re.findall(r'^(Package Names|App Sizes|App Data Sizes|Cache Sizes): (\[.*\])$', text, re.M)}
    names = arrays.get('Package Names') or []
    out = {}
    for info in subjects:
        if info['package'] in names:
            i = names.index(info['package'])
            out[info['package']] = {'code_bytes': arrays['App Sizes'][i], 'data_bytes': arrays['App Data Sizes'][i],
                                    'cache_bytes': arrays['Cache Sizes'][i]}
    return out


def footprint(info, sizes):
    """A. What the package occupies: its APK file(s), and code / data / cache as the system
    accounts them (diskstats_sizes)."""
    out = {'apks': info['apks'], 'apk_bytes': info['apk_bytes'], **(sizes or {}),
           'measured_at': datetime.datetime.now().astimezone().isoformat(timespec='seconds'),
           'sizes_from': 'dumpsys diskstats (App Sizes / App Data Sizes / Cache Sizes), computed when this was measured'}
    if info['system_app']:
        out['note'] = ('preinstalled on the read-only system image: code_bytes counts only what is under /data '
                       '(nothing), so apk_bytes is its code size; the image stores the APK as shipped by the '
                       'device maker, not as Play would install it')
    return out


def cold_start(info, wait=False):
    """B. One cold start: kill, start, wait for the first frame (what `am start -W` times).
    The host's load average is recorded right before and right after."""
    pkg = info['package']
    waited = wait_for_host() if wait else 0
    sh(f'am force-stop {pkg}')
    key(3)
    time.sleep(3)
    load = loads()
    out = sh(f"am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n '{info['launcher']}'", timeout=90)
    after = host_load()
    f = dict(re.findall(r'^(\w+): (.+)$', out, re.M))
    num = lambda k: int(f[k]) if f.get(k, '').isdigit() else None
    sample = {'total_time_ms': num('TotalTime'), 'wait_time_ms': num('WaitTime'), 'launch_state': f.get('LaunchState'),
              'status': f.get('Status'), 'activity': f.get('Activity'), 'load': load, 'host_load_after': after,
              'waited_for_host_s': waited}
    if f.get('LaunchState') != 'COLD' or sample['total_time_ms'] is None:
        sample['invalid'] = f"not a cold start: {f.get('LaunchState')}"
    elif max(load['host'], after) > HOST_LOAD_LIMIT:
        sample['invalid'] = f"host load {max(load['host'], after)} is above {HOST_LOAD_LIMIT:g}"
    return sample


def net_snapshot():
    """E. Bytes per UID since boot, from the kernel's per-UID counters as netstats prints them."""
    text = sh('dumpsys netstats detail', timeout=60)
    m = re.search(r'mAppUidStatsMap:\s*\n\s*uid rxBytes rxPackets txBytes txPackets\n((?:\s+\d+ \d+ \d+ \d+ \d+\n?)*)', text)
    if not m:
        return None
    snap = {}
    for line in m.group(1).splitlines():
        uid, rx, rxp, tx, txp = (int(x) for x in line.split())
        snap[uid] = (rx, rxp, tx, txp)
    return snap


def net_delta(a, b, uid, uid_names=None):
    if a is None or b is None:
        return {'error': 'no per-UID counters in dumpsys netstats'}
    x, y = a.get(uid, (0, 0, 0, 0)), b.get(uid, (0, 0, 0, 0))
    out = {'rx_bytes': y[0] - x[0], 'tx_bytes': y[2] - x[2], 'rx_packets': y[1] - x[1], 'tx_packets': y[3] - x[3]}
    # Everyone else who moved more than 20 kB in the window (Play services working for the app
    # would show up here, under its own UID).
    others = []
    for u, v in b.items():
        w = a.get(u, (0, 0, 0, 0))
        if u != uid and (v[0] - w[0]) + (v[2] - w[2]) > 20_000:
            others.append({'uid': u, 'name': (uid_names or {}).get(u), 'rx_bytes': v[0] - w[0], 'tx_bytes': v[2] - w[2]})
    out['other_uids'] = sorted(others, key=lambda o: -(o['rx_bytes'] + o['tx_bytes']))[:8]
    return out


def uid_names():
    names = {}
    for line in sh('pm list packages -U').splitlines():
        m = re.match(r'package:(\S+) uid:(\d+)', line)
        if m:
            names.setdefault(int(m.group(2)), m.group(1))
    return names


def meminfo(info):
    """C. PSS and RSS of every process that runs as the package's UID, from dumpsys meminfo."""
    procs = [(pid, name) for pid, (uid, name) in processes().items() if uid == info['uid']]
    out = {'processes': [], 'pss_kb': 0, 'rss_kb': 0}
    for pid, name in procs:
        text = sh(f'dumpsys meminfo {pid}', timeout=60)
        m = re.search(r'TOTAL PSS:\s+(\d+)\s+TOTAL RSS:\s+(\d+)', text)
        if not m:
            continue
        summary = {k.strip().lower().replace(' ', '_') + '_pss_kb': int(v) for k, v in re.findall(
            r'^\s+(Java Heap|Native Heap|Code|Stack|Graphics|Private Other|System):\s+(\d+)', text, re.M)}
        out['processes'].append({'pid': pid, 'name': name, 'pss_kb': int(m.group(1)), 'rss_kb': int(m.group(2)), **summary})
        out['pss_kb'] += int(m.group(1))
        out['rss_kb'] += int(m.group(2))
    if not out['processes']:
        out['error'] = 'no process of the package was running'
    return out


def gfx_reset(pkg):
    sh(f'dumpsys gfxinfo {pkg} reset >/dev/null')


def gfx_read(pkg):
    """D. Frame statistics since the reset, for each process of the package that draws."""
    text = sh(f'dumpsys gfxinfo {pkg}', timeout=60)
    sections = []
    for part in re.split(r'\n(?=\*\* Graphics info for pid )', text)[1:]:
        head = re.match(r'\*\* Graphics info for pid (\d+) \[(.+?)\]', part)
        one = lambda rx: (re.search(rx, part) or [None, None])[1]
        num = lambda rx: int(one(rx)) if one(rx) is not None else None
        janky = re.search(r'Janky frames: (\d+) \(([\d.]+)%\)', part)
        sections.append({
            'pid': int(head.group(1)), 'process': head.group(2),
            'frames': num(r'Total frames rendered: (\d+)'),
            'janky_frames': int(janky.group(1)) if janky else None,
            'janky_pct': float(janky.group(2)) if janky else None,
            'janky_legacy_pct': float(one(r'Janky frames \(legacy\): \d+ \(([\d.]+)%\)') or 'nan'),
            'p50_ms': num(r'50th percentile: (\d+)ms'), 'p90_ms': num(r'90th percentile: (\d+)ms'),
            'p95_ms': num(r'95th percentile: (\d+)ms'), 'p99_ms': num(r'99th percentile: (\d+)ms'),
            'missed_vsync': num(r'Number Missed Vsync: (\d+)'), 'slow_ui_thread': num(r'Number Slow UI thread: (\d+)'),
            'deadline_missed': num(r'Number Frame deadline missed: (\d+)'),
        })
    if not sections:
        return {'error': 'dumpsys gfxinfo printed no frame statistics'}
    main = max(sections, key=lambda s: s['frames'] or 0)
    return {**main, 'all_processes': sections}


def proc_snapshot():
    """CPU time of every process (utime + stime from /proc/<pid>/stat) and of the machine."""
    out = sh("cat /proc/uptime; echo ====; head -1 /proc/stat; echo ====; ps -A -o PID,UID,NAME; echo ====; cat /proc/[0-9]*/stat 2>/dev/null",
             timeout=60)
    parts = out.split('====')
    if len(parts) != 4:
        return None
    names = {}
    for line in parts[2].strip().splitlines()[1:]:
        p = line.split(None, 2)
        if len(p) == 3 and p[0].isdigit():
            names[int(p[0])] = (int(p[1]) if p[1].isdigit() else -1, p[2].strip())
    procs = {}
    for line in parts[3].strip().splitlines():
        m = re.match(r'(\d+) \((.*)\) (.*)$', line)
        if not m:
            continue
        rest = m.group(3).split()
        pid = int(m.group(1))
        uid, name = names.get(pid, (-1, m.group(2)))
        # rest[0] is field 3 (state): utime is field 14, stime 15, starttime 22.
        procs[pid] = {'uid': uid, 'name': name, 'ticks': int(rest[11]) + int(rest[12]), 'start': rest[19]}
    cpu = [int(x) for x in parts[1].split()[1:]]
    return {'uptime': float(parts[0].split()[0]), 'cpu': cpu, 'procs': procs}


def proc_delta(a, b, uid=None):
    """CPU seconds between two snapshots: the package's processes, the whole machine, and
    every other process that used a noticeable amount."""
    if a is None or b is None:
        return {'error': 'could not read /proc'}
    per_name = {}
    for pid, p in b['procs'].items():
        q = a['procs'].get(pid)
        ticks = p['ticks'] - (q['ticks'] if q and q['start'] == p['start'] else 0)
        if ticks > 0:
            e = per_name.setdefault((p['uid'], p['name']), 0)
            per_name[(p['uid'], p['name'])] = e + ticks
    gone = [q['name'] for pid, q in a['procs'].items() if pid not in b['procs']]
    d = [y - x for x, y in zip(a['cpu'], b['cpu'])]
    # /proc/stat: user nice system idle iowait irq softirq steal
    busy = d[0] + d[1] + d[2] + d[5] + d[6] + (d[7] if len(d) > 7 else 0)
    rows = sorted(({'uid': u, 'name': n, 'cpu_s': round(t / CLK_TCK, 2)} for (u, n), t in per_name.items()),
                  key=lambda r: -r['cpu_s'])
    window = round(b['uptime'] - a['uptime'], 2)
    out = {
        'window_s': window,
        # busy = user + nice + system + irq + softirq + steal; interrupt time belongs to no process
        'machine': {'busy_cpu_s': round(busy / CLK_TCK, 2), 'user_cpu_s': round((d[0] + d[1]) / CLK_TCK, 2),
                    'system_cpu_s': round(d[2] / CLK_TCK, 2), 'irq_cpu_s': round((d[5] + d[6]) / CLK_TCK, 2),
                    'idle_cpu_s': round(d[3] / CLK_TCK, 2), 'iowait_cpu_s': round(d[4] / CLK_TCK, 2)},
        'exited_during_window': gone[:20],
    }
    if uid is not None:
        mine = [r for r in rows if r['uid'] == uid]
        out['app_cpu_s'] = round(sum(r['cpu_s'] for r in mine), 2)
        out['app_processes'] = mine
        out['other_processes'] = [r for r in rows if r['uid'] != uid and r['cpu_s'] >= 0.05][:25]
        out['other_cpu_s'] = round(sum(r['cpu_s'] for r in rows if r['uid'] != uid), 2)
    else:
        out['processes'] = [r for r in rows if r['cpu_s'] >= 0.05][:25]
        out['all_processes_cpu_s'] = round(sum(r['cpu_s'] for r in rows), 2)
    return out


def idle_baseline(label, subjects):
    """F. 60 s of the device doing nothing, home screen showing, the packages stopped."""
    for info in subjects:
        sh(f"am force-stop {info['package']}")
    key(3)
    time.sleep(8)
    waited = wait_for_host()
    log(f'idle baseline ({label}): {WINDOW_SECONDS} s')
    load = loads()
    a = proc_snapshot()
    time.sleep(WINDOW_SECONDS)
    b = proc_snapshot()
    out = {'label': label, 'load': load, 'host_load_after': host_load(), 'waited_for_host_s': waited, **proc_delta(a, b)}
    if max(load['host'], out['host_load_after']) > HOST_LOAD_LIMIT:
        out['invalid'] = f"host load {max(load['host'], out['host_load_after'])} is above {HOST_LOAD_LIMIT:g}"
    return out


def media_session(pkg):
    """What the package's media session reports: state, position now (ms) and title."""
    text = sh('dumpsys media_session; echo ==UPTIME==; cat /proc/uptime')
    now_ms = float(text.rsplit('==UPTIME==', 1)[-1].split()[0]) * 1000 if '==UPTIME==' in text else None
    best = None
    for block in re.split(r'\n(?=\s+package=)', text):
        if not re.match(r'\s+package=' + re.escape(pkg) + r'\s', block):
            continue
        m = re.search(r'state=PlaybackState \{state=(\w+)\((\d+)\), position=(-?\d+).*?speed=([\d.]+), updated=(\d+)', block)
        if not m:
            continue
        position = int(m.group(3))
        if m.group(1) == 'PLAYING' and now_ms:
            position += int((now_ms - int(m.group(5))) * float(m.group(4)))
        title = (re.search(r'metadata: size=\d+, description=(.*)', block) or [None, None])[1]
        s = {'state': m.group(1), 'position_ms': position, 'title': title, 'sampled_at': time.time()}
        if best is None or s['state'] == 'PLAYING':
            best = s
    return best


def wait_until_playing(pkg, at_least_ms, timeout=90):
    """Polls the media session until the video is playing and at least this far in."""
    t0 = time.time()
    last = None
    while time.time() - t0 < timeout:
        last = media_session(pkg)
        if last and last['state'] == 'PLAYING' and last['position_ms'] >= at_least_ms:
            return last
        time.sleep(1)
    return None if last is None else {**last, 'timed_out': True}


def shown_video(info):
    """The size at which the video is decoded right now, from SurfaceFlinger's composition
    table: the row after the SurfaceView's name has the buffer's source crop (= the decoded
    size) and the frame rate the layer asked for."""
    shown = None
    lines = sh('dumpsys SurfaceFlinger', timeout=60).splitlines()
    for i, line in enumerate(lines[:-1]):
        # (the table shortens long layer names, so only the start of the package name is there;
        # the layer is missing from it for a moment after a rotation)
        if 'SurfaceView[' + info['package'][:12] in line and '|' in lines[i + 1]:
            cols = [c.strip() for c in lines[i + 1].split('|')]
            if len(cols) >= 7:
                crop = cols[5].split()
                frame = cols[4].split()
                fps = re.match(r'([\d.]+)', cols[6])
                if len(crop) == 4 and float(crop[2]) > 0:
                    shown = {'width': int(float(crop[2]) - float(crop[0])), 'height': int(float(crop[3]) - float(crop[1])),
                             'frame_rate': float(fps.group(1)) if fps else None,
                             'on_screen': [int(x) for x in frame] if len(frame) == 4 else None}
    return shown


def video_probe(info, since):
    """Which decoder the package holds and at what size the video is decoded and shown.
    `since` is a logcat timestamp from before playback started."""
    mine = {pid for pid, (uid, _) in processes().items() if uid == info['uid']}
    codecs = []
    pid = None
    for line in sh('dumpsys media.resource_manager').splitlines():
        m = re.match(r'\s+Pid: (\d+)', line)
        if m:
            pid = int(m.group(1))
        m = re.match(r'\s+Name: (\S+)', line)
        if m and pid in mine and m.group(1) not in codecs:
            codecs.append(m.group(1))
    shown = shown_video(info)
    # The codec's own log: every change of output format while the video played.
    sizes = []
    w = h = None
    video = False
    for line in sh(f"logcat -d -t '{since}' -s CCodecBuffers:D CCodec:D", timeout=60).splitlines():
        if ' output format changed ' in line:
            video = not re.search(r'aac|opus|vorbis|mp3|flac|audio', line)
            w = h = None
        m = re.search(r'int32_t (width|height) = (\d+)', line)
        if m and video:
            pid_m = re.match(r'\S+\s+\S+\s+(\d+)', line)
            if pid_m and int(pid_m.group(1)) in mine:
                if m.group(1) == 'width':
                    w = int(m.group(2))
                else:
                    h = int(m.group(2))
                if w and h:
                    if not sizes or sizes[-1] != [w, h]:
                        sizes.append([w, h])
                    w = h = None
    return {'codecs': codecs, 'shown': shown, 'decoded_sizes_in_order': sizes}


# ---- driving the two apps ------------------------------------------------------------------

class Driver:
    """What the harness needs an app to do. The base class can only start it."""
    can_search = False

    def __init__(self, info):
        self.info = info
        self.pkg = info['package']


class YtLiteDriver(Driver):
    can_search = True
    start_screen = 'Subscriptions feed, from the local cache (it refreshes from YouTube when the cache is over 15 minutes old)'

    def _tab(self, label):
        """Taps a tab of the bottom bar. False when it is not on screen."""
        nodes = ui_dump()
        tabs = [n for n in nodes if n.text == label and n.cls == 'TextView']
        if not tabs:
            return False
        tap(*max(tabs, key=lambda n: n.y1).center)
        time.sleep(1.5)
        return True

    def unfocus_search(self):
        """Typing with the hardware keyboard leaves the search field focused, its cursor
        blinking (a frame every half second). Leaving the tab and coming back shows the same
        results with nothing focused, as after the on-screen keyboard's Search key."""
        return self._tab('You') and self._tab('Search')

    def search(self, query):
        if not self._tab('Search'):
            return {'error': 'no Search tab on screen', 'screen': ui_texts(ui_dump())}
        for attempt in range(4):
            nodes = ui_dump()
            field = next((n for n in nodes if n.cls == 'EditText'), None)
            if not field:
                return {'error': 'no search field', 'screen': ui_texts(nodes)}
            if field.text == query:
                break
            if attempt == 3:
                return {'error': f'could not type the query (the field says "{field.text}")'}
            clear = next((n for n in nodes if n.desc == 'Clear'), None)
            if clear:
                tap(*clear.center)
                time.sleep(0.5)
            tap(field.x1 + 300, field.center[1])
            time.sleep(1)
            type_slowly(query)
            time.sleep(0.5)
        key(66)  # Enter = the keyboard's Search action
        t0 = time.time()
        while time.time() - t0 < 40:
            time.sleep(2)
            nodes = ui_dump()
            wall = find_wall(nodes)
            if wall:
                return {'wall': wall}
            if any(re.fullmatch(r'\d+:\d\d(:\d\d)?', n.text) for n in nodes):
                if 'mInputShown=true' in sh('dumpsys input_method'):
                    key(4)  # hides the on-screen keyboard if it came up anyway
                return {'results_after_s': round(time.time() - t0, 1), 'first_results': self._titles(nodes)[:4]}
            if any(n.text in ('Search failed', 'No results') for n in nodes):
                return {'error': 'search failed', 'screen': ui_texts(nodes)}
        return {'error': 'no results within 40 s'}

    @staticmethod
    def _titles(nodes):
        skip = {'Search', 'Subs', 'For you', 'Explore', 'You', 'Videos', 'Channels'}
        return [n.text for n in nodes if n.cls == 'TextView' and n.text and n.text not in skip
                and ' · ' not in n.text and not re.fullmatch(r'\d+:\d\d(:\d\d)?', n.text)]

    def set_max_quality(self, label):
        """Settings -> Playback -> Maximum quality (a tab switch; Search keeps its results)."""
        if not self._tab('You'):
            return f'no You tab ({ui_texts(ui_dump())[:4]})'
        nodes = ui_dump()
        gear = next((n for n in nodes if n.desc == 'Settings'), None)
        if gear:  # absent when Settings is already the page showing on this tab
            tap(*gear.center)
            time.sleep(1.5)
            nodes = ui_dump()
        choice = next((n for n in nodes if n.text == label), None)
        if not choice:
            return f'no "{label}" in Settings ({ui_texts(nodes)[:6]})'
        tap(*choice.center)
        time.sleep(1)
        back = next((n for n in nodes if n.desc == 'Back'), None)
        if back:
            tap(*back.center)
            time.sleep(1)
        return None

    def _play_card(self, title, flings, before_start):
        """Looks for the card with this title on the page showing, scrolling a little, and
        plays it from the start through its long-press menu (Start over when it has been
        played before, Watch otherwise). `before_start` runs right before that tap."""
        for attempt in range(flings + 1):
            nodes = ui_dump()
            card = next((n for n in nodes if n.text == title and n.cls == 'TextView'), None)
            # The thumbnail is the 16:9 box right above the title; it has to be clear of the top bar.
            if card and card.y1 - 300 > 520:
                x, y = 540, card.y1 - 300
                swipe(x, y, x, y, 1000)  # long-press
                time.sleep(1.5)
                menu = ui_dump()
                item = next((n for n in menu if n.text == 'Start over'), None) or next((n for n in menu if n.text == 'Watch'), None)
                if not item:
                    return {'error': 'the long-press menu did not open', 'screen': ui_texts(menu)}
                before_start()
                tap(*item.center)
                return {'opened_with': item.text}
            if card:  # its thumbnail is under the top bar: nudge the list down
                swipe(540, 900, 540, 1300, 600)
            else:     # further down the list
                swipe(540, 1700, 540, 800, 500)
            time.sleep(1.2)
        return None

    def open_video(self, title, video_id, before_start):
        """Plays the video from yt-lite's own History (You tab), where it is after the first
        time; that first time it is found by searching for its title. Search results change
        from one request to the next, so the results of the measured search cannot be relied on."""
        if self._tab('You'):
            played = self._play_card(title, 3, before_start)
            if played:
                return {**played, 'found_in': 'history'}
        found = self.search(title)
        if 'error' in found or 'wall' in found:
            return {'error': f"could not find the video: {found.get('error') or found.get('wall')}"}
        played = self._play_card(title, 4, before_start)
        if played:
            return {**played, 'found_in': 'a search for its title'}
        return {'error': f'"{title}" is neither in History nor in the results of a search for it'}

    def ads(self):
        return {'seen': False}

    def close_player(self):
        key(4)
        time.sleep(1.5)


class YouTubeDriver(Driver):
    can_search = True
    start_screen = ('Home, signed out: a feed of recommendations with ads once the device has some search or watch history, '
                    'an empty "Try searching to get started" prompt before that (cold_start.on_screen_after_4s has what was there)')

    def search(self, query):
        url = 'https://www.youtube.com/results?search_query=' + query.replace(' ', '+')
        sh(f"am start -a android.intent.action.VIEW -d '{url}' {self.pkg}")
        t0 = time.time()
        while time.time() - t0 < 40:
            time.sleep(2)
            nodes = ui_dump()
            wall = find_wall(nodes)
            if wall:
                return {'wall': wall}
            videos = [n.desc for n in nodes if n.desc.endswith('play video')]
            if videos:
                return {'results_after_s': round(time.time() - t0, 1),
                        'first_results': [v.split(' - ')[0][:80] for v in videos][:4],
                        'sponsored_on_first_screen': sum(1 for n in nodes if n.desc.startswith('Sponsored'))}
        return {'error': 'no results within 40 s', 'screen': ui_texts(ui_dump())}

    def open_video(self, title, video_id, before_start):
        before_start()
        sh(f"am start -a android.intent.action.VIEW -d 'https://www.youtube.com/watch?v={video_id}' {self.pkg}")
        return {'opened_with': 'watch link'}

    AD = re.compile(r'^(Skip ad|Skip ads|LIKE AD|SHARE AD|Close ad panel|Visit advertiser|My Ad Center)$')

    def _ad_nodes(self, nodes):
        return [n for n in nodes if self.AD.match(n.desc) or self.AD.match(n.text)]

    def ads(self):
        """Ads before the video: skipped as soon as YouTube allows, as a viewer would, and
        timed. The measured window only starts once the video itself is playing.

        The accessibility tree is the only place an ad shows (Skip ad, Visit advertiser, a seek
        bar as long as the ad). uiautomator returns it while an ad plays and gives up while
        the video plays (the watch page never goes idle then), so "no tree, and the media
        session says playing" is read as "the video": playback() checks afterwards that the
        position moved 60 s in the 60 s window, which an ad in it would break."""
        t0 = time.time()
        seen = skipped = False
        duration = confirmed = None
        while time.time() - t0 < 150:
            nodes = ui_dump()
            wall = find_wall(nodes)
            if wall:
                return {'wall': wall}
            bar = next((n.desc for n in nodes if n.cls == 'SeekBar' and ' of ' in n.desc), None)
            marks = self._ad_nodes(nodes)
            # An ad that has run out leaves its panel behind for a while; the seek bar says
            # whose clock is running.
            video_bar = bool(bar) and self._seconds(bar.split(' of ')[-1]) > 90
            if marks and not video_bar:
                seen = True
                duration = bar or duration
                skip = next((n for n in marks if n.desc in ('Skip ad', 'Skip ads')), None)
                if skip:
                    tap(*skip.center)
                    skipped = True
                time.sleep(1)
                continue
            session = media_session(self.pkg)
            playing = bool(session) and session['state'] == 'PLAYING'
            if nodes and playing and time.time() - t0 >= 3:
                confirmed = "the seek bar is the video's" if video_bar else 'no ad markers on screen'
                break
            if not nodes and playing:
                confirmed = 'no accessibility tree while playing, as during the video'
                break
            time.sleep(1)
        return {'seen': seen, 'skipped': skipped, 'seconds': round(time.time() - t0, 1) if seen else 0,
                'ad_seek_bar': duration, 'video_confirmed_by': confirmed}

    @staticmethod
    def _seconds(text):
        total = 0
        for n, unit in re.findall(r'(\d+) (hour|minute|second)', text):
            total += int(n) * {'hour': 3600, 'minute': 60, 'second': 1}[unit]
        return total

    def ad_on_screen(self):
        return [n.desc or n.text for n in self._ad_nodes(ui_dump())]

    def close_player(self):
        sh(f'am force-stop {self.pkg}')


def driver_for(info):
    return {YTLITE: YtLiteDriver, YOUTUBE: YouTubeDriver}.get(info['package'], Driver)(info)


# ---- the scenarios -------------------------------------------------------------------------

def playback(driver, raw_dir, tag, names):
    """C iii, E, F: the same 60 s of the same video (from 25 s in), full screen, landscape."""
    info, pkg = driver.info, driver.pkg
    out = {'video_id': VIDEO_ID, 'video_title': VIDEO_TITLE, 'load': loads()}
    begin = {}

    def before_start():
        # Right before the tap or the link that starts the video: finding it is not counted.
        begin['since'] = sh("date +'%m-%d %H:%M:%S.000'").strip()
        begin['net'] = net_snapshot()
        begin['t'] = time.time()

    opened = driver.open_video(VIDEO_TITLE, VIDEO_ID, before_start)
    out.update(opened)
    if 'error' in opened:
        return out
    since, net_cmd, t_cmd = begin['since'], begin['net'], begin['t']
    time.sleep(3)
    out['ads'] = driver.ads()
    if out['ads'].get('wall'):
        out['error'] = 'wall: ' + out['ads']['wall']
        return out
    playing = wait_until_playing(pkg, 1000, timeout=60)
    if not playing or playing.get('timed_out'):
        out['error'] = f'the video did not start playing within 60 s ({playing})'
        screenshot(raw_dir, f'{tag}-playback-failed')
        return out
    # From the tap (yt-lite) or the link (YouTube) to the video's own clock starting: where the
    # position stood when it was first seen playing says when it began. Ads are inside it.
    out['start_to_video_s'] = round(playing['sampled_at'] - t_cmd - playing['position_ms'] / 1000, 1)
    out['session_title'] = playing['title']
    sh('settings put system user_rotation 1')  # landscape: both players go full screen
    at = wait_until_playing(pkg, WINDOW_FROM_MS, timeout=60)
    if not at or at.get('timed_out'):
        out['error'] = f'the video stalled before {WINDOW_FROM_MS} ms ({at})'
        return out
    shown0 = shown_video(info)
    if shown0 is None:
        time.sleep(1.5)
        shown0 = shown_video(info)
    net0 = net_snapshot()
    pos0 = media_session(pkg)
    cpu0 = proc_snapshot()
    t0 = time.time()
    time.sleep(WINDOW_SECONDS / 2)
    shot = screenshot(raw_dir, f'{tag}-playback-mid')  # the one probe inside the window, for both apps
    time.sleep(max(0, WINDOW_SECONDS - (time.time() - t0)))
    cpu1 = proc_snapshot()
    pos1 = media_session(pkg)
    net1 = net_snapshot()
    out['window'] = {
        **proc_delta(cpu0, cpu1, info['uid']),
        'network': net_delta(net0, net1, info['uid'], names),
        'position_start_ms': pos0 and pos0['position_ms'],
        'position_end_ms': pos1 and pos1['position_ms'],
        'screenshot_mid_window': shot and os.path.basename(shot),  # kept with the log, not in the repository
    }
    if pos0 and pos1:
        advanced = (pos1['position_ms'] - pos0['position_ms']) / 1000
        out['window']['video_advanced_s'] = round(advanced, 1)
        if pos1['state'] != 'PLAYING' or abs(advanced - WINDOW_SECONDS) > 5:
            out['window']['invalid'] = (f"the video advanced {advanced:.0f} s in a {WINDOW_SECONDS} s window "
                                        f"(state {pos1['state']}): a stall, an ad, or the end of the video")
    # Everything from the tap or the link to the end of the window: start-up, ads, read-ahead.
    out['network_from_start'] = {**net_delta(net_cmd, net1, info['uid'], names), 'seconds': round(time.time() - t_cmd, 1)}
    out['memory'] = meminfo(info)
    out['video'] = {'shown_at_window_start': shown0, **video_probe(info, since)}
    screenshot(raw_dir, f'{tag}-playback-end')
    if hasattr(driver, 'ad_on_screen'):
        marks = driver.ad_on_screen()
        if marks:
            out['window']['ad_markers_after_window'] = marks
    sh('settings put system user_rotation 0')
    time.sleep(2)
    driver.close_player()
    return out


def session_problem(run):
    """Why a session does not count, or None. The whole session stands or falls together."""
    if run.get('error'):
        return 'a step failed: ' + run['error']
    if run['host_load_max'] > HOST_LOAD_LIMIT:
        return f"host load {run['host_load_max']} is above {HOST_LOAD_LIMIT:g}"
    for name in sorted(k for k in run if k.startswith('playback')):
        p = run[name]
        window = p.get('window') or {}
        if window.get('invalid'):
            return f"{name}: {window['invalid']}"
        if window.get('ad_markers_after_window'):
            return f'{name}: an ad was on screen at the end of the window'
        if VIDEO_TITLE.lower() not in (p.get('session_title') or '').lower():
            return f"{name}: the wrong video played ({p.get('session_title')})"
    return None


def load_run(driver, raw_dir, tag, names, variants):
    """One session of one package, with the host's load average at every step of it and the
    verdict on whether it counts."""
    waited = wait_for_host()
    samples = [{'at': 'start', **loads()}]
    run = session(driver, raw_dir, tag, names, variants, samples)
    sh(f'am force-stop {driver.pkg}; settings put system user_rotation 0')
    key(3)
    samples.append({'at': 'end', **loads()})
    run.update({'waited_for_host_s': waited, 'load_samples': samples, 'host_load_max': max(x['host'] for x in samples)})
    problem = session_problem(run)
    if problem:
        run['invalid'] = problem
    return run


def session(driver, raw_dir, tag, names, variants, samples):
    """One session of one package: cold start and idle, search, flings, playback."""
    info, pkg = driver.info, driver.pkg
    run = {'package': pkg, 'started': datetime.datetime.now().isoformat(timespec='seconds')}
    mark = lambda at: samples.append({'at': at, **loads()})

    # Cold start, then idle (C i, E).
    sh(f'am force-stop {pkg}')
    key(3)
    time.sleep(3)
    net0 = net_snapshot()
    start = cold_start(info)
    time.sleep(IDLE_SECONDS)
    net1 = net_snapshot()
    run['idle'] = {'start': start, 'seconds_after_start': IDLE_SECONDS, 'memory': meminfo(info),
                   'network': net_delta(net0, net1, info['uid'], names)}
    nodes = ui_dump()
    run['idle']['on_screen'] = ui_texts(nodes)
    screenshot(raw_dir, f'{tag}-idle')
    wall = find_wall(nodes)
    if wall:
        run['error'] = 'wall after start: ' + wall
        return run
    if not driver.can_search:
        return run

    # Search (C ii, E).
    log(f'  {pkg}: search')
    mark('before the search')
    net0 = net_snapshot()
    found = driver.search(SEARCH_QUERY)
    run['search'] = {'query': SEARCH_QUERY, **found}
    if 'error' in found or 'wall' in found:
        run['error'] = 'search: ' + (found.get('error') or 'wall: ' + found['wall'])
        screenshot(raw_dir, f'{tag}-search-failed')
        return run
    time.sleep(SETTLE_SECONDS)
    net1 = net_snapshot()
    run['search'].update({'network': net_delta(net0, net1, info['uid'], names), 'memory': meminfo(info), 'load': loads()})
    screenshot(raw_dir, f'{tag}-search')

    # Flings over the results (D): the same gestures for both packages.
    log(f'  {pkg}: flings')
    mark('before the flings')
    if hasattr(driver, 'unfocus_search'):
        run['scroll_preparation'] = {'search_field_unfocused': driver.unfocus_search()}
        net1 = net_snapshot()
    gfx_reset(pkg)
    for _ in range(FLINGS_DOWN):
        swipe(540, 1700, 540, 700, 300)
        time.sleep(1.2)
    for _ in range(FLINGS_UP):
        swipe(540, 700, 540, 1700, 300)
        time.sleep(1.2)
    run['scroll'] = {'flings_down': FLINGS_DOWN, 'flings_up': FLINGS_UP, **gfx_read(pkg)}
    net2 = net_snapshot()
    run['scroll']['network'] = net_delta(net1, net2, info['uid'], names)
    screenshot(raw_dir, f'{tag}-after-flings')

    # Playback (C iii, E, F), at the app's own settings and, for yt-lite, capped at 720p too.
    for variant in variants:
        name = 'playback' if variant == 'default' else f'playback_{variant}'
        log(f'  {pkg}: {name}')
        mark(f'before {name}')
        if variant != 'default':
            problem = driver.set_max_quality(variant)
            if problem:
                run[name] = {'error': problem}
                continue
        run[name] = playback(driver, raw_dir, f'{tag}-{variant}', names)
        if 'error' in run[name]:  # it gave up part-way: leave the player and landscape
            sh('settings put system user_rotation 0')
            time.sleep(1)
            driver.close_player()
        if variant != 'default':
            run[name]['max_quality_setting'] = variant
            problem = driver.set_max_quality('1080p')  # back to the app's default
            if problem:
                run[name]['restore_error'] = problem
        if 'error' in run[name]:
            run.setdefault('error', f"{name}: {run[name]['error']}")
        mark(f'after {name}')
    return run


def summarize(doc):
    """Medians and ranges of everything, flat, so report.mjs can print them."""
    s = {}
    fp = doc.get('footprint') or {}
    for k in ('apk_bytes', 'code_bytes', 'data_bytes', 'cache_bytes'):
        if fp.get(k) is not None:
            s[f'footprint.{k}'] = fp[k]
    all_starts = doc.get('cold_start', {}).get('runs', [])
    starts = [r for r in all_starts if not r.get('invalid')]
    if starts:
        s['cold_start.total_time_ms'] = stats([r['total_time_ms'] for r in starts], 0)
        s['cold_start.wait_time_ms'] = stats([r['wait_time_ms'] for r in starts], 0)
    if all_starts:
        s['cold_start.runs_not_counted'] = len(all_starts) - len(starts)
    # Sessions that do not count (see session_problem) stay in "runs" with the reason.
    runs = [r for r in doc.get('runs', []) if not r.get('invalid')]
    if doc.get('runs'):
        s['sessions.counted'] = len(runs)
        s['sessions.not_counted'] = len(doc['runs']) - len(runs)

    def col(path):
        out = []
        for r in runs:
            v = r
            for p in path.split('.'):
                v = v.get(p) if isinstance(v, dict) else None
            out.append(v)
        return out

    def add(name, path, digits=1):
        xs = col(path)
        if any(x is not None for x in xs):
            s[name] = stats(xs, digits)

    add('idle30s.pss_kb', 'idle.memory.pss_kb', 0)
    add('idle30s.rss_kb', 'idle.memory.rss_kb', 0)
    add('idle30s.rx_bytes', 'idle.network.rx_bytes', 0)
    add('idle30s.tx_bytes', 'idle.network.tx_bytes', 0)
    add('search.pss_kb', 'search.memory.pss_kb', 0)
    add('search.rss_kb', 'search.memory.rss_kb', 0)
    add('search.rx_bytes', 'search.network.rx_bytes', 0)
    add('search.tx_bytes', 'search.network.tx_bytes', 0)
    for k in ('frames', 'janky_pct', 'p50_ms', 'p90_ms', 'p95_ms', 'p99_ms'):
        add(f'scroll.{k}', f'scroll.{k}', 2)
    add('scroll.rx_bytes', 'scroll.network.rx_bytes', 0)
    add('scroll.tx_bytes', 'scroll.network.tx_bytes', 0)
    add('host_load_max_per_session', 'host_load_max', 2)
    for name in sorted({k for r in runs for k in r if k.startswith('playback')}):
        ok = [r for r in runs if isinstance(r.get(name), dict) and 'window' in r[name] and not r[name]['window'].get('invalid')]
        pick = lambda f: [f(r[name]) for r in ok]
        if not ok:
            continue
        s[f'{name}.pss_kb'] = stats(pick(lambda p: p['memory'].get('pss_kb')), 0)
        s[f'{name}.rss_kb'] = stats(pick(lambda p: p['memory'].get('rss_kb')), 0)
        s[f'{name}.app_cpu_s_per_60s'] = stats(pick(lambda p: p['window'].get('app_cpu_s')), 2)
        s[f'{name}.machine_busy_cpu_s_per_60s'] = stats(pick(lambda p: p['window'].get('machine', {}).get('busy_cpu_s')), 2)
        s[f'{name}.other_processes_cpu_s_per_60s'] = stats(pick(lambda p: p['window'].get('other_cpu_s')), 2)
        s[f'{name}.window_rx_bytes'] = stats(pick(lambda p: p['window']['network'].get('rx_bytes')), 0)
        s[f'{name}.window_tx_bytes'] = stats(pick(lambda p: p['window']['network'].get('tx_bytes')), 0)
        s[f'{name}.from_start_rx_bytes'] = stats(pick(lambda p: p['network_from_start'].get('rx_bytes')), 0)
        s[f'{name}.from_start_seconds'] = stats(pick(lambda p: p['network_from_start'].get('seconds')), 1)
        s[f'{name}.video_height_at_window_start'] = stats(pick(lambda p: (p['video'].get('shown_at_window_start') or {}).get('height')), 0)
        s[f'{name}.video_height_at_window_end'] = stats(pick(lambda p: (p['video'].get('shown') or {}).get('height')), 0)
        s[f'{name}.start_to_video_s'] = stats(pick(lambda p: p.get('start_to_video_s')), 1)
        s[f'{name}.ad_seconds_before_video'] = stats(pick(lambda p: p.get('ads', {}).get('seconds', 0)), 1)
    return s


CAVEATS = [
    'An emulator on a Mac, not a phone: absolute numbers do not transfer to hardware; compare the two apps, on this device only.',
    'Cold start is `am start -W` TotalTime: time to the first frame of the activity, not to useful content. The two apps '
    'show different things at that point (see subject.start_screen).',
    'Both apps run as ART left them (subject.dexopt). Neither has profile-guided compilation here, which a phone gets after some days of use.',
    'Memory is PSS/RSS of the processes running as the package UID. Decoder memory in the media services and GPU memory '
    '(reported as 0 on the emulator) are not included, for either app.',
    'Network is the kernel per-UID byte count. Traffic that Play services or other system components carry for an app is listed '
    'under other_uids, not added. During playback it reflects each player\'s chosen resolution and read-ahead, not just 60 s of video.',
    'YouTube ran signed out and is the version preinstalled on the system image; it cannot be updated without a Play Store sign-in.',
    'Footprint: code / data / cache are what the system accounted when they were read (footprint.measured_at), after whatever the '
    'apps had done until then. YouTube is a system app: its code is the APK on the read-only image.',
    'start_to_video_s compares a tap inside yt-lite, on a video it has played before (from its History), with a watch link sent to '
    'YouTube from outside. Ads before the video count; one that the accessibility tree does not expose is not itemized under "ads".',
    'YouTube shows ads (in search results, before videos); yt-lite does not. Ads before the video are skipped when YouTube allows and '
    'the playback window starts after them, so the window compares video with video; network_from_start includes the ads.',
    'Search results are not the same list in both apps (YouTube adds ads and Shorts shelves), so the flings scroll different content.',
    'Each app played at its own default quality, and they differ: see playback.video in each file. yt-lite hands ExoPlayer the whole '
    'HLS ladder (its Maximum quality setting did not limit streamed playback when this was written), YouTube picks for itself.',
    'Playback CPU on an emulator is indicative only: video is decoded by the emulator\'s decoder (c2.goldfish.*), which hands the '
    'work to the host, so guest CPU time leaves most of the decoding out and says nothing about a phone\'s hardware decoder.',
    'yt-lite was started from its demo profile: 9 subscriptions, some history, and downloaded videos that make up nearly all of '
    'its data size (68 MB it was asked to download, plus what its smart downloads had already fetched by themselves: 1.4 GB of '
    'their 5 GB default budget when the official pass ran). Smart downloads did not run during the pass (see preparation).',
]


def write(doc, name):
    os.makedirs(OUT_DIR, exist_ok=True)
    doc['written'] = datetime.datetime.now().astimezone().isoformat(timespec='seconds')
    if not doc.get('partial_runs'):  # (a later partial run keeps the full pass's reading)
        doc['machine']['load_avg'] = [round(x, 2) for x in os.getloadavg()]
    doc['summary'] = summarize(doc)
    path = os.path.join(OUT_DIR, name + '.json')
    with open(path, 'w') as f:
        json.dump(doc, f, indent=2)
        f.write('\n')
    return path


def run_starts(subjects, docs, start_runs, raw_dir, save):
    """B: the packages take turns; every run that does not count gets one more try at the end."""
    # One launch each that is not counted, so no package pays for being first after boot.
    for info in subjects:
        cold_start(info)
        time.sleep(5)
    for info in subjects:
        docs[info['package']]['cold_start'] = {'runs': [], 'warm_up_launches': 1}

    def one(info, label):
        sample = cold_start(info, wait=True)
        time.sleep(4)
        cs = docs[info['package']]['cold_start']
        if 'on_screen_after_4s' not in cs:
            cs['on_screen_after_4s'] = ui_texts(ui_dump())
            screenshot(raw_dir, f"start-{docs[info['package']]['name']}")
        log(f"start {label} {info['package']}: {sample['total_time_ms']} ms ({sample['launch_state']}) "
            f"host load {sample['load']['host']}{'  NOT COUNTED: ' + sample['invalid'] if sample.get('invalid') else ''}")
        sh(f"am force-stop {info['package']}")
        return sample

    for i in range(start_runs):
        # ... and swap who goes first, so drift hits both alike.
        for info in (subjects if i % 2 == 0 else subjects[::-1]):
            docs[info['package']]['cold_start']['runs'].append({'run': i + 1, **one(info, f'{i + 1}/{start_runs}')})
        save()
    for info in subjects:
        runs = docs[info['package']]['cold_start']['runs']
        for r in [r for r in runs if r.get('invalid')]:
            runs.append({'run': len(runs) + 1, 'rerun_of': r['run'], **one(info, f"again for {r['run']}")})
    save()


def run_sessions(subjects, docs, drivers, load_runs, raw_dir, names, variants, save):
    """C to F: sessions, the packages taking turns, between two idle baselines; every session
    (and baseline) that does not count gets one more try."""
    def baseline(label):
        b = idle_baseline(label, subjects)
        if b.get('invalid'):
            again = idle_baseline(label + ' (again)', subjects)
            again['rerun_of'] = label
            return [b, again]
        return [b]

    baselines = baseline('before')
    for i in range(load_runs):
        for info in (subjects if i % 2 == 0 else subjects[::-1]):
            pkg = info['package']
            log(f'session {i + 1}/{load_runs}: {pkg}')
            run = load_run(drivers[pkg], raw_dir, f"{docs[pkg]['name']}-run{i + 1}", names, variants(pkg))
            docs[pkg]['runs'].append({'run': i + 1, **run})
            log(f"  host load max {run['host_load_max']}{'  NOT COUNTED: ' + run['invalid'] if run.get('invalid') else ''}")
            save()
    for info in subjects:
        pkg = info['package']
        for r in [r for r in docs[pkg]['runs'] if r.get('invalid')]:
            log(f"session {r['run']} again: {pkg}")
            run = load_run(drivers[pkg], raw_dir, f"{docs[pkg]['name']}-run{r['run']}-again", names, variants(pkg))
            docs[pkg]['runs'].append({'run': len(docs[pkg]['runs']) + 1, 'rerun_of': r['run'], **run})
            log(f"  host load max {run['host_load_max']}{'  NOT COUNTED: ' + run['invalid'] if run.get('invalid') else ''}")
            save()
    baselines += baseline('after')
    for info in subjects:
        docs[info['package']]['idle_baseline'] = baselines
    save()


def main():
    global CLK_TCK
    ap = argparse.ArgumentParser()
    ap.add_argument('packages', nargs='*')
    ap.add_argument('--dry', action='store_true', help='one run of everything')
    ap.add_argument('--start-runs', type=int, default=int(os.environ.get('BENCH_ANDROID_START_RUNS', 10)))
    ap.add_argument('--load-runs', type=int, default=int(os.environ.get('BENCH_LOAD_RUNS', 3)))
    ap.add_argument('--only', default='footprint,start,load', help='comma-separated: footprint, start, load')
    ap.add_argument('--ytlite-720p', action='store_true',
                    help="also play the video in yt-lite with Maximum quality set to 720p (see android.sh)")
    args = ap.parse_args()
    packages = args.packages or [YTLITE, YOUTUBE]
    only = set(args.only.split(','))
    start_runs, load_runs = (1, 1) if args.dry else (args.start_runs, args.load_runs)

    if 'device' not in adb(['get-state']):
        sys.exit('no device: start the emulator first (scripts/bench/android.sh does)')
    raw_dir = os.path.join(SCRATCH, 'android-raw', datetime.datetime.now().strftime('%Y%m%d-%H%M%S'))
    os.makedirs(raw_dir, exist_ok=True)
    log(f'results: {OUT_DIR}   screenshots: {raw_dir}   official: {OFFICIAL}')

    machine, device = machine_info(), device_info()
    CLK_TCK = device['clk_tck'] or CLK_TCK
    notes = []
    prepare(notes)
    quiet = wait_quiet(limit=1.0, timeout=300) if OFFICIAL else wait_quiet()
    names = uid_names()
    subjects, docs, drivers = [], {}, {}
    for pkg in packages:
        info = package_info(pkg)
        if not info['launcher']:
            sys.exit(f'{pkg} is not installed or has no launcher activity')
        if OFFICIAL and info['debuggable']:
            sys.exit(f'{pkg} is a debuggable build: an official pass needs the release APK')
        driver = driver_for(info)
        info['start_screen'] = getattr(driver, 'start_screen', None)
        if pkg == YOUTUBE:
            info['notes'] = ['signed out', 'the version the system image ships (an older release); it cannot be updated '
                             'without signing in to the Play Store, so this is not the YouTube app of today']
        short = {YTLITE: 'yt-lite', YOUTUBE: 'youtube'}.get(pkg, pkg.split('.')[-1])
        subjects.append(info)
        drivers[pkg] = driver
        # Some scenarios only (--only): they replace their part of the file the full pass
        # wrote, when that file is about the same build; the rest of it stays as it was.
        previous = None
        path = os.path.join(OUT_DIR, f'android-{short}.json')
        if only != {'footprint', 'start', 'load'} and os.path.exists(path):
            with open(path) as f:
                previous = json.load(f)
            same = (previous.get('official') == OFFICIAL and previous.get('subject', {}).get('package') == pkg
                    and previous['subject'].get('version_code') == info['version_code'])
            previous = previous if same else None
        if previous:
            previous.setdefault('partial_runs', []).append({
                'scenarios': sorted(only), 'at': datetime.datetime.now().astimezone().isoformat(timespec='seconds'),
                'host_load': host_load(), 'why': os.environ.get('BENCH_NOTE')})
            previous.setdefault('full_pass_written', previous.get('written'))
            previous['caveats'] = CAVEATS
            docs[pkg] = previous
            continue
        docs[pkg] = {
            'schema': 'yt-lite-bench/1', 'name': f'android-{short}', 'official': OFFICIAL, 'written': None,
            'machine': machine, 'device': device, 'subject': info, 'scenario': 'android',
            'settings': {'query': SEARCH_QUERY, 'video_id': VIDEO_ID, 'video_title': VIDEO_TITLE, 'start_runs': start_runs,
                         'load_runs': load_runs, 'idle_seconds': IDLE_SECONDS, 'window_seconds': WINDOW_SECONDS,
                         'window_from_ms': WINDOW_FROM_MS, 'flings': [FLINGS_DOWN, FLINGS_UP],
                         'compared_with': [p for p in packages if p != pkg]},
            'preparation': {'notes': notes, 'quiet': quiet}, 'caveats': CAVEATS,
            'validity': {
                'host_load_limit': HOST_LOAD_LIMIT,
                'rule': f'A cold-start run, a session or an idle baseline is not counted when the host\'s 1-minute load average '
                        f'was above {HOST_LOAD_LIMIT:g} at any point it was sampled (cold start: right before and after; '
                        'session: at its start, before each step and at its end). A session is also not counted when a step '
                        'failed, when the video did not advance 60 s (within 5 s) in the playback window (an ad, a stall), when an '
                        'ad was on screen at the end of the window, or when the wrong video played. A session counts or does '
                        'not count as a whole.',
                'reruns': 'Everything not counted is kept, with the reason under "invalid", and repeated once after the '
                          'regular runs ("rerun_of"); there is no third attempt.',
                'screenshots': 'A screenshot of every step is kept with the run log, outside the repository.',
            },
            'runs': [],
        }
    save = lambda: [write(docs[i['package']], docs[i['package']]['name']) for i in subjects]

    try:
        if 'footprint' in only:
            log('footprint')
            sizes = diskstats_sizes(subjects)
            for info in subjects:
                docs[info['package']]['footprint'] = footprint(info, sizes.get(info['package']))
            save()

        if 'start' in only:
            run_starts(subjects, docs, start_runs, raw_dir, save)

        if 'load' in only:
            variants = lambda pkg: ['default'] + (['720p'] if pkg == YTLITE and args.ytlite_720p else [])
            run_sessions(subjects, docs, drivers, load_runs, raw_dir, names, variants, save)
    finally:
        restore(subjects)
        for path in save():
            log('wrote', path)


if __name__ == '__main__':
    main()
