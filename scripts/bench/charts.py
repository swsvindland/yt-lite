#!/usr/bin/env python3
"""charts.py: draws the charts in docs/benchmarks.md from the benchmark results.

Reads docs/benchmarks/data/*.json (written by run-all.sh and android.sh) and writes
docs/benchmarks/<name>-light.svg and <name>-dark.svg: small horizontal bar panels, the
median of each metric per subject, yt-lite highlighted and the others in gray. Every bar is
labeled with its subject and value, so nothing depends on color; docs/benchmarks.md has the
same numbers as tables, with the ranges.

How to run (stdlib only):
  scripts/bench/charts.py                  # from the repository root
  scripts/bench/charts.py --data DIR --out DIR
"""
import argparse
import json
import os
import sys
import textwrap

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))

THEMES = {
    "light": dict(surface="#fcfcfb", ink="#0b0b0b", ink2="#52514e", muted="#898781",
                  axis="#c3c2b7", accent="#2a78d6", other="#93918a", border="#e1e0d9"),
    "dark": dict(surface="#1a1a19", ink="#f0efec", ink2="#c3c2b7", muted="#898781",
                 axis="#383835", accent="#3987e5", other="#6a6963", border="#2c2c2a"),
}
FONT = 'system-ui, -apple-system, "Segoe UI", Helvetica, Arial, sans-serif'

WIDTH = 760
PAD = 20
VALUE_W = 150      # room right of the longest bar for its value
ROW_H = 30
BAR_H = 16
PANEL_GAP = 20


def esc(text):
    return str(text).replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def load(data_dir, name):
    path = os.path.join(data_dir, name + ".json")
    if not os.path.exists(path):
        return None
    with open(path) as f:
        return json.load(f)


def metric(data_dir, name, key):
    """(median, runs) of a summary metric; runs is None for a plain number. None when missing."""
    doc = load(data_dir, name)
    if doc is None:
        return None
    value = (doc.get("summary") or {}).get(key)
    runs = None
    if isinstance(value, dict):
        runs = value.get("n")
        value = value.get("median")
    return (value, runs) if isinstance(value, (int, float)) else None


def fmt(value, unit, digits=None):
    if digits is None:
        digits = 0 if abs(value) >= 100 else 1 if abs(value) >= 10 else 2
    text = f"{value:,.{digits}f}"
    return f"{text} {unit}".strip()


def bar_path(x, y, w, h, r=4):
    """Square at the baseline (left), rounded at the data end (right)."""
    w = max(w, 1.5)
    r = min(r, w, h / 2)
    return (f"M{x:.1f},{y:.1f} h{w - r:.1f} a{r},{r} 0 0 1 {r},{r} v{h - 2 * r:.1f} "
            f"a{r},{r} 0 0 1 -{r},{r} h-{w - r:.1f} z")


def render(chart, data_dir, theme):
    c = THEMES[theme]
    # Subject names sit right-aligned against the baseline: size their column to the longest.
    longest = max(len(row["label"]) for panel in chart["panels"] for row in panel["rows"])
    label_w = round(longest * 6.9) + 18
    plot_w = WIDTH - 2 * PAD - label_w - VALUE_W
    x0 = PAD + label_w
    out = []
    y = PAD
    out.append(f'<text x="{PAD}" y="{y + 16}" font-size="16" font-weight="600" '
               f'fill="{c["ink"]}">{esc(chart["title"])}</text>')
    y += 26
    if chart.get("subtitle"):
        out.append(f'<text x="{PAD}" y="{y + 12}" font-size="12" fill="{c["ink2"]}">'
                   f'{esc(chart["subtitle"])}</text>')
        y += 20
    y += 10
    drawn = 0
    for panel in chart["panels"]:
        rows = []
        for row in panel["rows"]:
            found = metric(data_dir, row["file"], row["key"])
            if found is None:
                print(f"  missing: {row.get('file')} / {row.get('key')}", file=sys.stderr)
                continue
            value, runs = found
            rows.append((row, value * row.get("scale", 1), runs))
        if not rows:
            continue
        drawn += 1
        out.append(f'<text x="{PAD}" y="{y + 13}" font-size="13" font-weight="600" '
                   f'fill="{c["ink"]}">{esc(panel["title"])}</text>')
        if panel.get("note"):
            out.append(f'<text x="{PAD}" y="{y + 30}" font-size="11.5" fill="{c["muted"]}">'
                       f'{esc(panel["note"])}</text>')
        y += 44 if panel.get("note") else 26
        top = y
        biggest = max(v for _, v, _ in rows) or 1
        for row, value, runs in rows:
            cy = y + ROW_H / 2
            fill = c["accent"] if row.get("ours") else c["other"]
            weight = "600" if row.get("ours") else "400"
            out.append(f'<text x="{x0 - 10}" y="{cy + 4:.1f}" font-size="12.5" '
                       f'font-weight="{weight}" text-anchor="end" fill="{c["ink"]}">'
                       f'{esc(row["label"])}</text>')
            w = plot_w * value / biggest
            out.append(f'<path d="{bar_path(x0, cy - BAR_H / 2, w, BAR_H)}" fill="{fill}"/>')
            label = fmt(value, panel.get("unit", ""), panel.get("digits"))
            if runs == 1:
                label += "  (one run)"   # a median of one: say so on the bar
            out.append(f'<text x="{x0 + max(w, 1.5) + 8:.1f}" y="{cy + 4:.1f}" font-size="12.5" '
                       f'font-weight="{weight}" fill="{c["ink"]}" '
                       f'style="font-variant-numeric: tabular-nums">{esc(label)}</text>')
            y += ROW_H
        out.append(f'<line x1="{x0}" y1="{top - 2}" x2="{x0}" y2="{y + 2}" stroke="{c["axis"]}" '
                   f'stroke-width="1"/>')
        y += PANEL_GAP
    if not drawn:
        return None
    if chart.get("footer"):
        for line in textwrap.wrap(chart["footer"], 112):   # 112 characters fit the width
            out.append(f'<text x="{PAD}" y="{y + 6}" font-size="11.5" fill="{c["muted"]}">'
                       f'{esc(line)}</text>')
            y += 16
        y += 2
    height = y + PAD - 8
    head = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height:.0f}" '
            f'viewBox="0 0 {WIDTH} {height:.0f}" font-family=\'{FONT}\' role="img" '
            f'aria-label="{esc(chart["title"])}">\n'
            f'<rect x="0.5" y="0.5" width="{WIDTH - 1}" height="{height - 1:.0f}" rx="10" '
            f'fill="{c["surface"]}" stroke="{c["border"]}"/>\n')
    return head + "\n".join(out) + "\n</svg>\n"


def charts():
    """What to draw. `file` is a result file's name, `key` a metric in its summary."""
    lite, chrome, webkit = "yt-lite (Mac app)", "youtube.com in Chrome", "youtube.com in WebKit"
    a_lite, a_yt = "yt-lite", "YouTube app"

    def three(key, lite_file, chrome_file, webkit_file, lite_key=None, scale=1):
        return [
            dict(label=lite, file=lite_file, key=lite_key or key, ours=True, scale=scale),
            dict(label=chrome, file=chrome_file, key=key, scale=scale),
            dict(label=webkit, file=webkit_file, key=key, scale=scale),
        ]

    def two(key, scale=1):
        return [
            dict(label=a_lite, file="android-yt-lite", key=key, ours=True, scale=scale),
            dict(label=a_yt, file="android-youtube", key=key, scale=scale),
        ]

    webkit_note = "WebKit is the engine Safari uses, here in a bare window."
    codec_note = ("YouTube gave each a different codec at 1080p: H.264 to yt-lite, AV1 to Chrome, "
                  "VP9 to WebKit.")
    return [
        dict(
            name="summary",
            title="yt-lite's Mac app next to youtube.com",
            subtitle="Medians on the same Mac (Apple M1 Max). Shorter bars are better.",
            footer=webkit_note + " Details and caveats: docs/benchmarks.md",
            panels=[
                dict(title="Memory with a list of videos on screen", unit="MB", digits=0,
                     note="The app, or a fresh browser with one tab: every process, 30 s after loading",
                     rows=three("memory_all_processes_mb", "ytlite-browse-cold",
                                "chrome-browse", "webkit-browse",
                                lite_key="memory_with_attributed_helpers_mb")),
                dict(title="CPU time to play 30 s of the same 1080p video", unit="CPU-s",
                     note=codec_note,
                     rows=three("cpu_s_per_window", "ytlite-playback-early",
                                "chrome-playback-early", "webkit-playback-early")),
            ],
        ),
        dict(
            name="desktop-playback",
            title="Playing the same video: yt-lite's Mac app and youtube.com",
            subtitle="Medians. Apple M1 Max, macOS 27.2. Shorter bars are better.",
            footer=codec_note + " " + webkit_note,
            panels=[
                dict(title="CPU time used in 30 s of playback",
                     note="The app or browser and the helper processes macOS runs for it, "
                          "from 4 s into the video",
                     unit="CPU-s",
                     rows=three("cpu_s_per_window", "ytlite-playback-early",
                                "chrome-playback-early", "webkit-playback-early")),
                dict(title="Memory while playing",
                     note="Physical footprint of every process of the app or browser",
                     unit="MB", digits=0,
                     rows=three("memory_all_processes_mb", "ytlite-playback-early",
                                "chrome-playback-early", "webkit-playback-early",
                                lite_key="memory_with_attributed_helpers_mb")),
            ],
        ),
        dict(
            name="desktop-browse",
            title="Opening a list of videos: yt-lite's Mac app and youtube.com",
            subtitle="Medians, cold start. yt-lite shows its Subscriptions feed; the browsers "
                     "a youtube.com results page.",
            footer=webkit_note,
            panels=[
                dict(title="Memory once the list is idle", unit="MB", digits=0,
                     note="Physical footprint of every process, 30 s after loading",
                     rows=three("memory_all_processes_mb", "ytlite-browse-cold",
                                "chrome-browse", "webkit-browse",
                                lite_key="memory_with_attributed_helpers_mb")),
                dict(title="CPU time from launch to idle", unit="CPU-s",
                     rows=three("cpu_s_launch_to_idle", "ytlite-browse-cold",
                                "chrome-browse", "webkit-browse")),
            ],
        ),
        dict(
            name="android",
            title="On Android: yt-lite and the YouTube app",
            subtitle="Medians, same emulator (Pixel 9, Android 16). Shorter bars are better.",
            footer="An emulator, not a phone: compare the two apps, not the absolute numbers.",
            panels=[
                dict(title="Download size (APK)", unit="MB",
                     rows=two("footprint.apk_bytes", scale=1 / 1048576)),
                dict(title="Cold start to first frame", unit="ms", digits=0,
                     rows=two("cold_start.total_time_ms")),
                dict(title="Memory while playing a video", unit="MB", digits=0,
                     note="PSS of the app's processes, 60 s into playback",
                     rows=two("playback.pss_kb", scale=1 / 1024)),
                dict(title="Janky frames while scrolling search results", unit="%",
                     note="The same flings in both apps; the lists themselves differ",
                     rows=two("scroll.janky_pct")),
                dict(title="Downloaded during 60 s of playback", unit="MB",
                     note="yt-lite played 1080p throughout; YouTube started at 720p",
                     rows=two("playback.window_rx_bytes", scale=1 / 1048576)),
            ],
        ),
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--data", default=os.path.join(ROOT, "docs", "benchmarks", "data"))
    parser.add_argument("--out", default=os.path.join(ROOT, "docs", "benchmarks"))
    args = parser.parse_args()
    os.makedirs(args.out, exist_ok=True)
    for chart in charts():
        for theme in THEMES:
            svg = render(chart, args.data, theme)
            if svg is None:
                print(f"skipped {chart['name']}: no data", file=sys.stderr)
                break
            path = os.path.join(args.out, f"{chart['name']}-{theme}.svg")
            with open(path, "w") as f:
                f.write(svg)
            print("wrote", os.path.relpath(path, ROOT))


if __name__ == "__main__":
    main()
