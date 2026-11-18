#!/usr/bin/env python3
"""procstat.py: process metrics for the desktop benchmark (macOS, no sudo, stdlib only).

What it measures
  * CPU time, phys_footprint and CPU energy (nanojoules, Apple silicon) of every process
    owned by the current user, straight from the kernel (libproc `proc_pid_rusage`).
  * A "subject tree": the given root pids, their descendants, and the XPC services macOS
    holds them responsible for (VTDecoderXPCService, com.apple.WebKit.*, ...), found with
    `responsibility_get_pid_responsible_for_pid`.
  * The whole machine over a window: busy CPU ticks of all cores (`host_statistics`), the
    CPU-time delta of every user-owned process, and (best effort, through setuid `ps`) of
    processes owned by other users (WindowServer, coreaudiod, kernel_task). Whatever the
    per-process list misses is still inside the machine-wide busy total.
  * `top`'s POWER column ("energy impact") and the GPU's "Device Utilization %" (ioreg),
    sampled every few seconds during a window.
  * `footprint`'s phys_footprint for the subject tree (the number Activity Monitor shows).

How to run
  procstat.py tree   --roots PID[,PID...] [--footprint]
  procstat.py window --roots PID[,PID...] --seconds 60 [--no-top] [--label idle]
  procstat.py window --seconds 60                 # no subject: machine baseline
Output is one JSON document on stdout. The other bench scripts call this; see run-all.sh.

`ps` and `top` can stall for minutes on a heavily loaded machine, so every external tool
runs under a timeout and its absence is recorded (`"ps_ok": false`), never fatal.
"""
import argparse
import ctypes
import json
import os
import re
import subprocess
import sys
import threading
import time

libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)

MY_UID = os.getuid()


class ShortBsdInfo(ctypes.Structure):  # PROC_PIDT_SHORTBSDINFO: readable for any process
    _fields_ = [
        ("pid", ctypes.c_uint32), ("ppid", ctypes.c_uint32), ("pgid", ctypes.c_uint32),
        ("status", ctypes.c_uint32), ("comm", ctypes.c_char * 16), ("flags", ctypes.c_uint32),
        ("uid", ctypes.c_uint32), ("gid", ctypes.c_uint32), ("ruid", ctypes.c_uint32),
        ("rgid", ctypes.c_uint32), ("svuid", ctypes.c_uint32), ("svgid", ctypes.c_uint32),
        ("rfu", ctypes.c_uint32),
    ]


RUSAGE_FIELDS = (
    "uuid0 uuid1 user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size "
    "resident_size phys_footprint proc_start_abstime proc_exit_abstime child_user_time "
    "child_system_time child_pkg_idle_wkups child_interrupt_wkups child_pageins "
    "child_elapsed_abstime diskio_bytesread diskio_byteswritten cpu_time_qos_default "
    "cpu_time_qos_maintenance cpu_time_qos_background cpu_time_qos_utility cpu_time_qos_legacy "
    "cpu_time_qos_user_initiated cpu_time_qos_user_interactive billed_system_time "
    "serviced_system_time logical_writes lifetime_max_phys_footprint instructions cycles "
    "billed_energy serviced_energy interval_max_phys_footprint runnable_time flags user_ptime "
    "system_ptime pinstructions pcycles energy_nj penergy_nj"
).split()


class RusageV6(ctypes.Structure):  # rusage_info_v6, padded
    _fields_ = [(n, ctypes.c_uint64) for n in RUSAGE_FIELDS] + [("pad", ctypes.c_uint64 * 24)]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


_tb = Timebase()
libc.mach_timebase_info(ctypes.byref(_tb))
TICK_NS = _tb.numer / _tb.denom  # rusage times are mach ticks on Apple silicon

libc.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
libc.responsibility_get_pid_responsible_for_pid.argtypes = [ctypes.c_int]
libc.responsibility_get_pid_responsible_for_pid.restype = ctypes.c_int
libc.mach_host_self.restype = ctypes.c_uint32
libc.host_statistics.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p]


def host_cpu_ticks():
    """Busy/idle ticks summed over all cores (1 tick = 1/100 s of one core)."""
    info = (ctypes.c_uint32 * 4)()
    count = ctypes.c_uint32(4)
    r = libc.host_statistics(libc.mach_host_self(), 3, ctypes.byref(info), ctypes.byref(count))
    if r != 0:
        return None
    return {"user": info[0], "system": info[1], "idle": info[2], "nice": info[3]}


def list_pids():
    buf = (ctypes.c_int * 16384)()
    n = libc.proc_listallpids(buf, ctypes.sizeof(buf))
    return [buf[i] for i in range(max(n, 0))]


def proc_path(pid):
    buf = ctypes.create_string_buffer(4096)
    n = libc.proc_pidpath(pid, buf, 4096)
    return buf.value.decode("utf-8", "replace") if n > 0 else ""


def proc_args(pid):
    """argv of a same-user process (sysctl kern.procargs2), or []."""
    mib = (ctypes.c_int * 3)(1, 49, pid)
    size = ctypes.c_size_t(0)
    if libc.sysctl(mib, 3, None, ctypes.byref(size), None, 0) != 0 or size.value == 0:
        return []
    buf = ctypes.create_string_buffer(size.value)
    if libc.sysctl(mib, 3, buf, ctypes.byref(size), None, 0) != 0:
        return []
    raw = buf.raw[: size.value]
    argc = int.from_bytes(raw[:4], "little")
    parts = raw[4:].split(b"\0")
    # exec path, padding NULs, then argv
    rest = [p for p in parts[1:]]
    while rest and rest[0] == b"":
        rest.pop(0)
    return [p.decode("utf-8", "replace") for p in rest[:argc]]


def snapshot(want_args_for=None):
    """Every process: identity for all, rusage for the ones this user owns."""
    procs = {}
    ru = RusageV6()
    for pid in list_pids():
        s = ShortBsdInfo()
        if libc.proc_pidinfo(pid, 13, 0, ctypes.byref(s), ctypes.sizeof(s)) <= 0:
            continue
        p = {"pid": pid, "ppid": s.ppid, "uid": s.uid, "comm": s.comm.decode("utf-8", "replace")}
        if libc.proc_pid_rusage(pid, 6, ctypes.byref(ru)) == 0:
            p["cpu_s"] = (ru.user_time + ru.system_time) * TICK_NS / 1e9
            p["cpu_user_s"] = ru.user_time * TICK_NS / 1e9
            p["cpu_sys_s"] = ru.system_time * TICK_NS / 1e9
            p["child_cpu_s"] = (ru.child_user_time + ru.child_system_time) * TICK_NS / 1e9
            p["footprint"] = ru.phys_footprint
            p["footprint_peak"] = ru.lifetime_max_phys_footprint
            p["energy_j"] = ru.energy_nj / 1e9
            p["wakeups"] = ru.pkg_idle_wkups + ru.interrupt_wkups
            p["disk_read"] = ru.diskio_bytesread
            p["disk_written"] = ru.diskio_byteswritten
            p["start"] = ru.proc_start_abstime
        procs[pid] = p
    return {"mono": time.monotonic(), "wall": time.time(), "host": host_cpu_ticks(), "procs": procs}


def subject_tree(procs, roots):
    """Roots, their descendants, and processes macOS holds a tree member responsible for."""
    tree = set(r for r in roots if r in procs)
    changed = True
    responsible = {}
    while changed:
        changed = False
        for pid, p in procs.items():
            if pid in tree:
                continue
            if p["ppid"] in tree:
                tree.add(pid)
                changed = True
                continue
            if p["uid"] != MY_UID or pid == os.getpid():
                continue
            if pid not in responsible:
                responsible[pid] = libc.responsibility_get_pid_responsible_for_pid(pid)
            if responsible[pid] in tree and responsible[pid] != pid:
                tree.add(pid)
                p["via"] = "responsible"
                changed = True
    return tree


def ps_other_users(procs, timeout=12):
    """CPU time of processes this user can't read (setuid ps), in small batches."""
    pids = [pid for pid, p in procs.items() if "cpu_s" not in p]
    out, ok = {}, True
    for i in range(0, len(pids), 40):
        batch = pids[i : i + 40]
        try:
            r = subprocess.run(
                ["/bin/ps", "-o", "pid=,time=", "-p", ",".join(map(str, batch))],
                capture_output=True, text=True, timeout=timeout,
            )
        except subprocess.TimeoutExpired:
            ok = False
            break
        for line in r.stdout.splitlines():
            m = re.match(r"\s*(\d+)\s+(?:(\d+)-)?(?:(\d+):)?(\d+):(\d+(?:\.\d+)?)", line)
            if m:
                days, hours, mins, secs = m.group(2), m.group(3), m.group(4), m.group(5)
                out[int(m.group(1))] = (
                    int(days or 0) * 86400 + int(hours or 0) * 3600 + int(mins) * 60 + float(secs)
                )
    return out, ok


def run_footprint(pids, timeout=60):
    """`footprint`'s phys_footprint per pid, in bytes."""
    if not pids:
        return {}, True
    cmd = ["/usr/bin/footprint", "-f", "bytes", "--noCategories"]
    for pid in pids:
        cmd += ["-p", str(pid)]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return {}, False
    out = {}
    current = None
    for line in r.stdout.splitlines():
        m = re.match(r"^(.*) \[(\d+)\]: (?:64|32)-bit\s+Footprint: (\d+) B", line)
        if m:
            out[int(m.group(2))] = int(m.group(3))
            continue
        m = re.match(r"^(.*) \[(\d+)\]", line)
        if m:
            current = int(m.group(2))
            continue
        m = re.match(r"^\s*(?:phys_footprint|Footprint): (\d+) B", line)
        if m and current is not None and current not in out:
            out[current] = int(m.group(1))
    return out, bool(out)


def describe(p, with_args=True):
    d = {k: p[k] for k in ("pid", "ppid", "comm") if k in p}
    d["path"] = proc_path(p["pid"])
    if with_args and p.get("uid") == MY_UID:
        args = proc_args(p["pid"])
        # Chrome's helpers say what they are in --type / --utility-sub-type.
        kind = [a for a in args if a.startswith(("--type=", "--utility-sub-type="))]
        if kind:
            d["kind"] = " ".join(kind)
    if "via" in p:
        d["via"] = p["via"]
    return d


def cmd_tree(args):
    snap = snapshot()
    procs = snap["procs"]
    roots = [int(x) for x in args.roots.split(",") if x]
    tree = sorted(subject_tree(procs, roots))
    fp, fp_ok = (run_footprint(tree) if args.footprint else ({}, None))
    rows = []
    for pid in tree:
        p = procs[pid]
        d = describe(p)
        for k in ("cpu_s", "child_cpu_s", "footprint", "footprint_peak", "energy_j", "wakeups"):
            if k in p:
                d[k] = p[k]
        if pid in fp:
            d["footprint_tool"] = fp[pid]
        rows.append(d)
    total = lambda k: sum(r.get(k, 0) for r in rows)
    json.dump(
        {
            "wall": snap["wall"],
            "roots": roots,
            "processes": rows,
            "total_cpu_s": total("cpu_s"),
            # CPU of helpers that already exited and were reaped by a root (Chrome's browser).
            "reaped_children_cpu_s": sum(procs[r].get("child_cpu_s", 0) for r in roots if r in procs),
            "total_footprint_rusage": total("footprint"),
            "total_footprint_tool": total("footprint_tool") if fp else None,
            "total_energy_j": total("energy_j"),
            "footprint_tool_ok": fp_ok,
        },
        sys.stdout,
    )


class TopSampler(threading.Thread):
    """`top -l N -s S -stats pid,cpu,power,command` in the background; the first sample
    (totals since boot) is dropped."""

    def __init__(self, seconds, interval=5):
        super().__init__(daemon=True)
        self.samples = int(seconds // interval) + 1
        self.interval = interval
        self.proc = None
        self.text = ""
        self.deadline = seconds + 45

    def run(self):
        try:
            self.proc = subprocess.Popen(
                ["/usr/bin/top", "-l", str(self.samples), "-s", str(self.interval),
                 "-stats", "pid,cpu,power,command"],
                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
            )
            self.text, _ = self.proc.communicate(timeout=self.deadline)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            try:
                self.text, _ = self.proc.communicate(timeout=5)
            except Exception:
                pass
        except Exception:
            pass

    def result(self):
        """{pid: {"cpu_pct": mean, "power": mean, "command"}} over the valid samples."""
        blocks = re.split(r"^Processes:", self.text or "", flags=re.M)[1:]
        if len(blocks) < 2:
            return None, 0
        blocks = blocks[1:]
        acc = {}
        for b in blocks:
            body = b.split("\nPID", 1)
            if len(body) < 2:
                continue
            for line in body[1].splitlines()[1:]:
                m = re.match(r"\s*(\d+)\*?\s+([\d.]+)\s+([\d.]+)\s+(.*\S)\s*$", line)
                if m:
                    a = acc.setdefault(int(m.group(1)), {"cpu": 0.0, "power": 0.0, "command": m.group(4)})
                    a["cpu"] += float(m.group(2))
                    a["power"] += float(m.group(3))
        n = len(blocks)
        return {pid: {"cpu_pct": a["cpu"] / n, "power": a["power"] / n, "command": a["command"]}
                for pid, a in acc.items()}, n


def gpu_utilization():
    try:
        r = subprocess.run(["/usr/sbin/ioreg", "-r", "-d", "1", "-w", "0", "-c", "AGXAccelerator"],
                           capture_output=True, text=True, timeout=5)
        m = re.search(r'"Device Utilization %"=(\d+)', r.stdout)
        return int(m.group(1)) if m else None
    except Exception:
        return None


def cmd_window(args):
    roots = [int(x) for x in args.roots.split(",") if x] if args.roots else []
    top = None
    if not args.no_top:
        top = TopSampler(args.seconds)
        top.start()
    a = snapshot()
    other_a, ps_ok_a = ps_other_users(a["procs"])
    t_start = time.monotonic()
    gpu = []
    while True:
        left = args.seconds - (time.monotonic() - t_start)
        if left <= 0:
            break
        time.sleep(min(5.0, left))
        g = gpu_utilization()
        if g is not None:
            gpu.append(g)
    b = snapshot()
    elapsed = b["mono"] - a["mono"]
    other_b, ps_ok_b = ps_other_users(b["procs"])

    tree = subject_tree(b["procs"], roots) | subject_tree(a["procs"], roots)
    deltas = []
    user_total = 0.0
    for pid, pb in b["procs"].items():
        pa = a["procs"].get(pid)
        if "cpu_s" in pb:
            same = pa is not None and pa.get("start") == pb.get("start")
            d_cpu = pb["cpu_s"] - (pa["cpu_s"] if same else 0.0)
            d_energy = pb["energy_j"] - (pa["energy_j"] if same else 0.0)
            d_wake = pb["wakeups"] - (pa["wakeups"] if same else 0)
            user_total += d_cpu
            deltas.append((pid, d_cpu, d_energy, d_wake, True))
        elif pid in other_b and pid in other_a:
            deltas.append((pid, other_b[pid] - other_a[pid], None, None, False))
    # Processes that exited inside the window lose their last moments; note how many.
    exited = [pid for pid in a["procs"] if pid not in b["procs"]]
    listed_other = sum(d[1] for d in deltas if not d[4])

    rows = []
    for pid, d_cpu, d_energy, d_wake, mine in deltas:
        in_tree = pid in tree
        if not in_tree and d_cpu < 0.05:
            continue
        p = b["procs"][pid]
        row = describe(p, with_args=in_tree)
        row.update({"cpu_s": round(d_cpu, 4), "cpu_pct": round(100 * d_cpu / elapsed, 2), "subject": in_tree})
        if d_energy is not None:
            row["energy_j"] = round(d_energy, 4)
            row["wakeups"] = d_wake
        if not mine:
            row["source"] = "ps"
        if "footprint" in p and in_tree:
            row["footprint_rusage"] = p["footprint"]
        rows.append(row)
    rows.sort(key=lambda r: -r["cpu_s"])

    fp, fp_ok = run_footprint(sorted(tree & set(b["procs"]))) if roots else ({}, None)
    for r in rows:
        if r["pid"] in fp:
            r["footprint_tool"] = fp[r["pid"]]

    top_stats, top_n = (None, 0)
    if top is not None:
        top.join(timeout=60)
        top_stats, top_n = top.result()
        if top_stats:
            for r in rows:
                t = top_stats.get(r["pid"])
                if t:
                    r["top_cpu_pct"] = round(t["cpu_pct"], 2)
                    r["top_power"] = round(t["power"], 2)

    host = None
    if a["host"] and b["host"]:
        d = {k: (b["host"][k] - a["host"][k]) / 100.0 for k in a["host"]}
        busy = d["user"] + d["system"] + d["nice"]
        host = {
            "busy_cpu_s": round(busy, 2),
            "idle_cpu_s": round(d["idle"], 2),
            "busy_pct_of_one_core": round(100 * busy / elapsed, 1),
            "user_owned_processes_cpu_s": round(user_total, 2),
            # kernel, WindowServer, coreaudiod and other processes this user can't read
            "not_user_owned_cpu_s": round(busy - user_total, 2),
            # ... of which ps could itemize (they are in "others" with source "ps") ...
            "other_users_itemized_cpu_s": round(listed_other, 2) if (ps_ok_a and ps_ok_b) else None,
            # ... and the rest: kernel_task (ps does not list it) and processes that exited
            "kernel_and_unlisted_cpu_s": round(busy - user_total - listed_other, 2) if (ps_ok_a and ps_ok_b) else None,
        }
    subj = [r for r in rows if r["subject"]]
    out = {
        "label": args.label,
        "seconds": round(elapsed, 3),
        "roots": roots,
        "host": host,
        "subject": {
            "cpu_s": round(sum(r["cpu_s"] for r in subj), 3),
            "cpu_pct": round(100 * sum(r["cpu_s"] for r in subj) / elapsed, 2),
            "energy_j": round(sum(r.get("energy_j", 0) for r in subj), 3),
            "avg_power_w": round(sum(r.get("energy_j", 0) for r in subj) / elapsed, 3),
            "wakeups_per_s": round(sum(r.get("wakeups", 0) or 0 for r in subj) / elapsed, 1),
            "top_power": round(sum(r.get("top_power", 0) for r in subj), 2) if top_stats else None,
            "footprint_tool": sum(r.get("footprint_tool", 0) for r in subj) if fp else None,
            "footprint_rusage": sum(r.get("footprint_rusage", 0) for r in subj),
            "processes": subj,
        } if roots else None,
        # Everything else that used >= 0.05 s CPU in the window, busiest first.
        "others": [r for r in rows if not r["subject"]][:60],
        "gpu_utilization_pct": {"mean": round(sum(gpu) / len(gpu), 1), "max": max(gpu), "samples": len(gpu)} if gpu else None,
        "ps_ok": ps_ok_a and ps_ok_b,
        "top_samples": top_n,
        "footprint_tool_ok": fp_ok,
        "processes_exited_during_window": len(exited),
        "process_count": len(b["procs"]),
    }
    json.dump(out, sys.stdout)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    t = sub.add_parser("tree")
    t.add_argument("--roots", required=True)
    t.add_argument("--footprint", action="store_true")
    w = sub.add_parser("window")
    w.add_argument("--roots", default="")
    w.add_argument("--seconds", type=float, default=60)
    w.add_argument("--no-top", action="store_true")
    w.add_argument("--label", default="")
    a = ap.parse_args()
    {"tree": cmd_tree, "window": cmd_window}[a.cmd](a)


if __name__ == "__main__":
    main()
