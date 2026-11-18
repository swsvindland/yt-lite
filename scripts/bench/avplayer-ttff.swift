// avplayer-ttff.swift: how long AVPlayer takes to show the first frame of an HLS stream.
//
// What it measures: from just before the AVPlayerItem is created (the moment yt-lite hands
// the resolver's HLS master playlist URL to AVPlayer) to
//   first_frame_ms        the first decoded video frame is available (AVPlayerItemVideoOutput)
//   ready_for_display_ms  AVPlayerView reports its first frame ready to show
//   ready_to_play_ms      AVPlayerItem.status == .readyToPlay
//   playing_ms            AVPlayer.timeControlStatus == .playing
// The player is set up the way the app does it (ios/YtLite/PlayerWindow.swift): AVPlayerItem
// with preferredMaximumResolution capped at the max height, AVPlayerView in a 1280x720
// window, play() at once. This is AVPlayer startup measured OUTSIDE the app: the app's own
// window opening and SwiftUI work are not in it. Volume is 0 (the audio pipeline still runs).
//
// With --play-seconds N it keeps playing for N more seconds and reports what AVPlayer
// settled on (variant bitrate, frame size, codec, dropped frames) from its access log.
//
// How to run:
//   swiftc -O -o avplayer-ttff avplayer-ttff.swift
//   ./avplayer-ttff <hls-url> [--max-height 1080] [--play-seconds 0] [--timeout 60]
// Prints one JSON object. (scripts/bench/build.sh compiles it; app-ttff.mjs runs it.)

import AppKit
import AVFoundation
import AVKit
import CoreVideo

var urlArg: String?
var maxHeight = 1080
var playSeconds = 0.0
var timeout = 60.0
var argv = Array(CommandLine.arguments.dropFirst())
while !argv.isEmpty {
    let a = argv.removeFirst()
    switch a {
    case "--max-height": maxHeight = Int(argv.removeFirst()) ?? 1080
    case "--play-seconds": playSeconds = Double(argv.removeFirst()) ?? 0
    case "--timeout": timeout = Double(argv.removeFirst()) ?? 60
    default: urlArg = a
    }
}
let streamURL: URL
if let urlArg, let parsed = URL(string: urlArg) {
    streamURL = parsed
} else {
    FileHandle.standardError.write("usage: avplayer-ttff <hls-url> [--max-height 1080] [--play-seconds 0] [--timeout 60]\n".data(using: .utf8)!)
    exit(2)
}

final class Bench: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    var player: AVPlayer!
    var item: AVPlayerItem!
    var output: AVPlayerItemVideoOutput!
    var view: AVPlayerView!
    var t0 = 0.0
    var result: [String: Any] = [:]
    var observations: [NSKeyValueObservation] = []
    var poll: DispatchSourceTimer?
    var finished = false

    func ms() -> Double { ((CACurrentMediaTime() - t0) * 1000 * 10).rounded() / 10 }

    func applicationDidFinishLaunching(_ note: Notification) {
        window = NSWindow(contentRect: NSRect(x: 120, y: 120, width: 1280, height: 720),
                          styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        window.title = "yt-lite bench: AVPlayer first frame"
        view = AVPlayerView(frame: window.contentView!.bounds)
        view.autoresizingMask = [.width, .height]
        view.controlsStyle = .floating
        view.updatesNowPlayingInfoCenter = false
        window.contentView!.addSubview(view)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        // One turn of the run loop so the window is up before the clock starts.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.start() }
    }

    func start() {
        t0 = CACurrentMediaTime()
        item = AVPlayerItem(url: streamURL)
        item.preferredMaximumResolution = CGSize(width: maxHeight * 2, height: maxHeight)
        output = AVPlayerItemVideoOutput(pixelBufferAttributes: nil)
        item.add(output)
        player = AVPlayer(playerItem: item)
        player.volume = 0
        observations.append(item.observe(\.status, options: [.new]) { [weak self] item, _ in
            guard let self else { return }
            if item.status == .readyToPlay, self.result["ready_to_play_ms"] == nil { self.result["ready_to_play_ms"] = self.ms() }
            if item.status == .failed { self.finish(error: item.error?.localizedDescription ?? "player item failed") }
        })
        observations.append(player.observe(\.timeControlStatus, options: [.new]) { [weak self] player, _ in
            guard let self else { return }
            if player.timeControlStatus == .playing, self.result["playing_ms"] == nil { self.result["playing_ms"] = self.ms() }
        })
        observations.append(view.observe(\.isReadyForDisplay, options: [.new]) { [weak self] view, _ in
            guard let self else { return }
            if view.isReadyForDisplay, self.result["ready_for_display_ms"] == nil { self.result["ready_for_display_ms"] = self.ms() }
        })
        view.player = player
        player.play()

        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now(), repeating: .milliseconds(2), leeway: .milliseconds(1))
        timer.setEventHandler { [weak self] in self?.tick() }
        timer.resume()
        poll = timer
        DispatchQueue.main.asyncAfter(deadline: .now() + timeout) { [weak self] in
            guard let self, self.result["first_frame_ms"] == nil else { return }
            self.finish(error: "no video frame within \(Int(timeout)) s")
        }
    }

    func tick() {
        guard result["first_frame_ms"] == nil else { return }
        let t = output.itemTime(forHostTime: CACurrentMediaTime())
        guard output.hasNewPixelBuffer(forItemTime: t), let buffer = output.copyPixelBuffer(forItemTime: t, itemTimeForDisplay: nil) else { return }
        result["first_frame_ms"] = ms()
        result["first_frame_size"] = "\(CVPixelBufferGetWidth(buffer))x\(CVPixelBufferGetHeight(buffer))"
        poll?.cancel()
        poll = nil
        // Let the display and playing notifications land, then report (or keep playing).
        DispatchQueue.main.asyncAfter(deadline: .now() + max(playSeconds, 1.5)) { self.finish(error: nil) }
    }

    func finish(error: String?) {
        guard !finished else { return }
        finished = true
        if let error { result["error"] = error }
        result["max_height"] = maxHeight
        result["presentation_size"] = "\(Int(item.presentationSize.width))x\(Int(item.presentationSize.height))"
        result["played_seconds"] = (CMTimeGetSeconds(player.currentTime()) * 100).rounded() / 100
        if let track = item.tracks.first(where: { $0.assetTrack?.mediaType == .video }),
           let desc = track.assetTrack?.formatDescriptions.first {
            let format = desc as! CMFormatDescription
            let code = CMFormatDescriptionGetMediaSubType(format)
            let chars = [24, 16, 8, 0].map { Character(UnicodeScalar(UInt8((code >> $0) & 0xff))) }
            result["video_codec"] = String(chars)
            result["frame_rate"] = track.currentVideoFrameRate
        }
        if let events = item.accessLog()?.events {
            result["access_log"] = events.map { e -> [String: Any] in
                ["indicated_bitrate": e.indicatedBitrate, "observed_bitrate": e.observedBitrate,
                 "average_video_bitrate": e.averageVideoBitrate, "average_audio_bitrate": e.averageAudioBitrate,
                 "bytes_transferred": e.numberOfBytesTransferred, "media_requests": e.numberOfMediaRequests,
                 "dropped_video_frames": e.numberOfDroppedVideoFrames, "stalls": e.numberOfStalls,
                 "startup_time_s": e.startupTime, "duration_watched_s": e.durationWatched,
                 "transfer_duration_s": e.transferDuration,
                 "host": URL(string: e.uri ?? "")?.host ?? ""]
            }
        }
        if let errors = item.errorLog()?.events, !errors.isEmpty {
            result["error_log"] = errors.map { "\($0.errorStatusCode) \($0.errorDomain) \($0.errorComment ?? "")" }
        }
        player.pause()
        let data = try! JSONSerialization.data(withJSONObject: result, options: [.sortedKeys])
        print(String(data: data, encoding: .utf8)!)
        exit(error == nil ? 0 : 1)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = Bench()
app.delegate = delegate
app.run()
