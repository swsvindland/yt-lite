// winlist.swift: where a process's windows are, and how much of each is actually visible.
//
// What it reports (JSON on stdout): whether the screen is locked or asleep, the displays,
// and for every on-screen window of the given pids its bounds and the fraction of it not
// covered by windows in front of it. A covered or hidden window is throttled by the system
// (no compositing, video frames not shown), so the benchmark records this and flags runs
// where the subject's window was not visible. Needs no permissions (no window titles).
//
// How to run:  swiftc -O -o winlist winlist.swift && ./winlist <pid> [<pid> ...]
// (scripts/bench/build.sh compiles it; app.mjs and web.mjs call it.)

import AppKit
import CoreGraphics
import Foundation

let pids = Set(CommandLine.arguments.dropFirst().compactMap { Int($0) })
let list = (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]) ?? []

struct Win {
    let pid: Int
    let owner: String
    let layer: Int
    let alpha: Double
    let bounds: CGRect
}

var wins: [Win] = []
for w in list {
    guard let pid = w[kCGWindowOwnerPID as String] as? Int,
          let b = w[kCGWindowBounds as String] as? [String: Any],
          let rect = CGRect(dictionaryRepresentation: b as CFDictionary) else { continue }
    wins.append(Win(
        pid: pid,
        owner: w[kCGWindowOwnerName as String] as? String ?? "",
        layer: w[kCGWindowLayer as String] as? Int ?? 0,
        alpha: w[kCGWindowAlpha as String] as? Double ?? 1,
        bounds: rect
    ))
}

// The list is front to back. A window is covered where an opaque-ish normal window (or a
// higher layer, except the menu bar and tiny overlays) in front of it overlaps.
var out: [[String: Any]] = []
for (i, w) in wins.enumerated() where pids.contains(w.pid) && w.layer == 0 && w.bounds.width >= 200 && w.bounds.height >= 120 {
    var visible = 0
    var total = 0
    var coveredBy = Set<String>()
    let n = 24
    for ix in 0..<n {
        for iy in 0..<n {
            let p = CGPoint(x: w.bounds.minX + (CGFloat(ix) + 0.5) * w.bounds.width / CGFloat(n),
                            y: w.bounds.minY + (CGFloat(iy) + 0.5) * w.bounds.height / CGFloat(n))
            total += 1
            var covered = false
            for front in wins[..<i] where front.alpha > 0.1 && front.layer >= 0 && front.layer < 20 && front.pid != w.pid {
                if front.bounds.contains(p) {
                    covered = true
                    coveredBy.insert(front.owner)
                    break
                }
            }
            if !covered { visible += 1 }
        }
    }
    out.append([
        "pid": w.pid,
        "owner": w.owner,
        "x": Int(w.bounds.minX), "y": Int(w.bounds.minY),
        "width": Int(w.bounds.width), "height": Int(w.bounds.height),
        "visible_fraction": Double(visible) / Double(max(total, 1)),
        "covered_by": Array(coveredBy).sorted(),
    ])
}

let session = CGSessionCopyCurrentDictionary() as? [String: Any] ?? [:]
let displays = NSScreen.screens.map { s -> [String: Any] in
    ["width": Int(s.frame.width), "height": Int(s.frame.height), "scale": Double(s.backingScaleFactor),
     "refresh_hz": s.maximumFramesPerSecond]
}
let frontmost = NSWorkspace.shared.frontmostApplication
let doc: [String: Any] = [
    "screen_locked": (session["CGSSessionScreenIsLocked"] as? Bool) ?? false,
    "display_asleep": CGDisplayIsAsleep(CGMainDisplayID()) != 0,
    "displays": displays,
    "frontmost_pid": Int(frontmost?.processIdentifier ?? 0),
    "frontmost_app": frontmost?.localizedName ?? "",
    "windows": out,
]
let data = try JSONSerialization.data(withJSONObject: doc, options: [.sortedKeys])
print(String(data: data, encoding: .utf8)!)
