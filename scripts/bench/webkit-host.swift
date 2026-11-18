// webkit-host.swift: a bare WKWebView window, standing in for Safari in the benchmark.
//
// What it is: Safari's engine (the system WebKit, with its WebContent / GPU / Networking
// processes) in a 1440x900 window, with a non-persistent data store (nothing shared with
// Safari: no cookies, history or sign-ins, nothing left behind), autoplay allowed, and
// Safari's user-agent string so youtube.com serves what it serves Safari. It is not Safari:
// no Safari UI, extensions, content blockers or Safari-only networking features.
// It measures nothing itself. web.mjs drives it over stdin/stdout, one JSON object per
// line, and measures the process tree from outside:
//   {"id":1,"cmd":"navigate","url":"https://..."}
//   {"id":2,"cmd":"eval","js":"<expression returning a JSON string>"}
//   {"id":3,"cmd":"info"}        pids of the web content process, WebKit version
//   {"id":5,"cmd":"activate"}    bring the window to the front
//   {"id":6,"cmd":"click","x":10,"y":20}   a real mouse click at page coordinates
//   {"id":4,"cmd":"quit"}
// Replies: {"id":N,"ok":true,"value":...} or {"id":N,"ok":false,"error":"..."}.
//
// How to run:
//   swiftc -O -o webkit-host webkit-host.swift
//   ./webkit-host --probes page-probes.js [--ua-suffix "Version/26.0 Safari/605.1.15"]
// (scripts/bench/build.sh compiles it; lib/webkit.mjs starts it.)

import AppKit
import WebKit

// macOS attributes helper processes (here WebKit's WebContent / GPU / Networking services)
// to a "responsible" process: normally the app the user launched. Started from a script,
// that would be the terminal, so the host re-executes itself once, disclaiming that
// inheritance, and becomes responsible for its own helpers. procstat.py finds the
// helpers through exactly that link.
@_silgen_name("responsibility_spawnattrs_setdisclaim")
func responsibility_spawnattrs_setdisclaim(_ attrs: UnsafeMutablePointer<posix_spawnattr_t?>, _ disclaim: Int32) -> Int32

if getenv("BENCH_DISCLAIMED") == nil {
    setenv("BENCH_DISCLAIMED", "1", 1)
    var attr: posix_spawnattr_t?
    posix_spawnattr_init(&attr)
    posix_spawnattr_setflags(&attr, Int16(POSIX_SPAWN_SETEXEC))
    _ = responsibility_spawnattrs_setdisclaim(&attr, 1)
    var path = [CChar](repeating: 0, count: 4096)
    var size = UInt32(path.count)
    _NSGetExecutablePath(&path, &size)
    let args: [UnsafeMutablePointer<CChar>?] = CommandLine.arguments.map { strdup($0) } + [nil]
    var pid: pid_t = 0
    posix_spawn(&pid, path, nil, &attr, args, environ) // replaces this process; returns only on failure
}

var probesPath: String?
var uaSuffix: String?
var argv = Array(CommandLine.arguments.dropFirst())
while !argv.isEmpty {
    let a = argv.removeFirst()
    switch a {
    case "--probes": probesPath = argv.removeFirst()
    case "--ua-suffix": uaSuffix = argv.removeFirst()
    default: break
    }
}

func emit(_ object: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: object, options: []),
          var line = String(data: data, encoding: .utf8) else { return }
    line += "\n"
    FileHandle.standardOutput.write(line.data(using: .utf8)!)
}

final class Host: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKUIDelegate {
    var window: NSWindow!
    var webView: WKWebView!
    var buffer = Data()

    func applicationDidFinishLaunching(_ note: Notification) {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.mediaTypesRequiringUserActionForPlayback = []
        config.preferences.isElementFullscreenEnabled = true
        if let uaSuffix { config.applicationNameForUserAgent = uaSuffix }
        if let probesPath, let source = try? String(contentsOfFile: probesPath, encoding: .utf8) {
            config.userContentController.addUserScript(
                WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
        // A 1440x900 window like Chrome's, title bar included (the page gets about 1440x870).
        let style: NSWindow.StyleMask = [.titled, .closable, .resizable, .miniaturizable]
        let content = NSWindow.contentRect(forFrameRect: NSRect(x: 60, y: 60, width: 1440, height: 900), styleMask: style)
        window = NSWindow(contentRect: content, styleMask: style, backing: .buffered, defer: false)
        window.title = "yt-lite bench: WebKit"
        webView = WKWebView(frame: window.contentView!.bounds, configuration: config)
        webView.autoresizingMask = [.width, .height]
        webView.navigationDelegate = self
        webView.uiDelegate = self
        window.contentView!.addSubview(webView)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)

        FileHandle.standardInput.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            DispatchQueue.main.async {
                guard let self else { return }
                if data.isEmpty { exit(0) } // the driver went away
                self.buffer.append(data)
                while let nl = self.buffer.firstIndex(of: 0x0a) {
                    let line = self.buffer.subdata(in: self.buffer.startIndex..<nl)
                    self.buffer.removeSubrange(self.buffer.startIndex...nl)
                    self.handle(line)
                }
            }
        }
        emit(["event": "ready", "pid": Int(ProcessInfo.processInfo.processIdentifier)])
    }

    func handle(_ line: Data) {
        guard let msg = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any],
              let cmd = msg["cmd"] as? String else { return }
        let id = msg["id"] as? Int ?? 0
        switch cmd {
        case "navigate":
            guard let s = msg["url"] as? String, let url = URL(string: s) else {
                emit(["id": id, "ok": false, "error": "bad url"])
                return
            }
            webView.load(URLRequest(url: url))
            emit(["id": id, "ok": true])
        case "eval":
            webView.evaluateJavaScript(msg["js"] as? String ?? "") { value, error in
                if let error {
                    emit(["id": id, "ok": false, "error": error.localizedDescription])
                } else if let value, JSONSerialization.isValidJSONObject([value]) {
                    emit(["id": id, "ok": true, "value": value])
                } else {
                    emit(["id": id, "ok": true, "value": NSNull()])
                }
            }
        case "info":
            var info: [String: Any] = ["host_pid": Int(ProcessInfo.processInfo.processIdentifier)]
            // The tab's web content process (private but long-standing property).
            if webView.responds(to: Selector(("_webProcessIdentifier"))),
               let pid = webView.value(forKey: "_webProcessIdentifier") as? Int {
                info["web_content_pid"] = pid
            }
            info["disclaimed"] = getenv("BENCH_DISCLAIMED") != nil
            let webkit = Bundle(path: "/System/Library/Frameworks/WebKit.framework")
            info["webkit_version"] = webkit?.infoDictionary?["CFBundleVersion"] as? String ?? ""
            let safari = Bundle(path: "/Applications/Safari.app")
            info["safari_version"] = safari?.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
            info["window"] = ["width": Int(window.frame.width), "height": Int(window.frame.height)]
            info["occluded"] = !window.occlusionState.contains(.visible)
            webView.evaluateJavaScript("navigator.userAgent") { value, _ in
                info["user_agent"] = value as? String ?? ""
                emit(["id": id, "ok": true, "value": info])
            }
        case "click":
            // A real mouse click at page coordinates (x from the left, y from the top).
            guard let x = msg["x"] as? Double, let y = msg["y"] as? Double else {
                emit(["id": id, "ok": false, "error": "click needs x and y"])
                return
            }
            let inView = NSPoint(x: x, y: webView.isFlipped ? y : Double(webView.bounds.height) - y)
            let inWindow = webView.convert(inView, to: nil)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                if let event = NSEvent.mouseEvent(with: type, location: inWindow, modifierFlags: [],
                                                  timestamp: ProcessInfo.processInfo.systemUptime,
                                                  windowNumber: window.windowNumber, context: nil,
                                                  eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0) {
                    window.sendEvent(event)
                }
            }
            emit(["id": id, "ok": true])
        case "activate":
            NSApp.activate(ignoringOtherApps: true)
            window.makeKeyAndOrderFront(nil)
            emit(["id": id, "ok": true])
        case "quit":
            emit(["id": id, "ok": true])
            exit(0)
        default:
            emit(["id": id, "ok": false, "error": "unknown command"])
        }
    }

    // New-window requests (target=_blank) load in place: there is only one view.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if navigationAction.targetFrame == nil { webView.load(navigationAction.request) }
        return nil
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        emit(["event": "web_content_process_terminated"])
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = Host()
app.delegate = delegate
app.run()
