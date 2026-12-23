import AVFoundation
import os
#if canImport(UIKit)
import UIKit
#endif

/// Whether playback should be running, whatever the system did to the player. Kept apart
/// from AVPlayer so the rules can be read (and tested) by themselves.
struct PlaybackIntent: Equatable {
    /// What stopped playback that the user didn't ask to stop.
    enum Loss { case backgrounding, interruption }

    private(set) var loss: Loss?
    private var playingOnLeaving = false
    private var restarts = 0

    mutating func started() { loss = nil }

    /// Paused by the user, or by unplugged headphones: stays paused.
    mutating func pausedOnPurpose() {
        loss = nil
        playingOnLeaving = false
    }

    mutating func pausedByBackgrounding() { loss = .backgrounding }
    mutating func interrupted() { loss = .interruption }

    /// The app is about to leave the screen (or something is covering it).
    mutating func leavingScreen(playing: Bool) {
        playingOnLeaving = playing
        restarts = 0
    }

    /// It's in the background now, or back on screen. Playback that stopped on the way,
    /// without the user or an interruption stopping it, was stopped by the system.
    mutating func settled(playing: Bool) {
        if playingOnLeaving, !playing, loss == nil { loss = .backgrounding }
        playingOnLeaving = false
    }

    /// Whether to start again what backgrounding stopped. A few times at most: if the system
    /// keeps pausing it, it stays paused.
    mutating func restartAfterBackgrounding() -> Bool {
        guard loss == .backgrounding else { return false }
        loss = nil
        guard restarts < 3 else { return false }
        restarts += 1
        return true
    }
}

/// Keeps playback going through what stops an AVPlayer without the user asking: the phone
/// locking, calls and Siri, the media server restarting, and YouTube refusing a stream URL
/// partway (they expire after about 6 hours, and only work from the network they were given
/// to: leaving Wi-Fi for cellular ends them). Follows whichever AVPlayer is active (video or
/// audio only), like `NowPlaying`.
@MainActor
final class PlaybackSession {
    static let shared = PlaybackSession()

    /// Kept by the phone; read them with
    /// `log collect --device` and `log show --predicate 'subsystem == "yt-lite"'`.
    private let log = Logger(subsystem: "yt-lite", category: "playback")

    private weak var player: AVPlayer?
    private var video: Video?
    private var audioOnly = false
    private var hidePicture: () -> Void = {}
    private var restart: (URL, Double) -> Void = { _, _ in }

    private var intent = PlaybackIntent()
    /// The player was last told to play, not pause.
    private var wantsPlay = false
    /// The system took the audio session. A player that runs on without it has no sound.
    private var sessionLost = false
    /// This player can't go on: playing needs a new one.
    private var broken = false
    private var recovering = false
    private var lastRecovery: (videoID: String, position: Double, at: Date)?

    private var observers: [NSObjectProtocol] = []
    private var statusObserver: NSKeyValueObservation?

    private init() {
        #if !os(macOS)
        observeSystem()
        #endif
    }

    /// Sound that plays with the ring switch off, the screen locked and in Picture in Picture.
    /// Slow the first time, so the app asks for it off the main thread as it launches
    /// (`prepareAudio`), and `activate` waits for that if it hasn't finished.
    nonisolated private static func configureAudio() {
        #if !os(macOS)
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        #endif
    }
    nonisolated private static let configuredAudio: Void = configureAudio()

    nonisolated static func prepareAudio() {
        Task.detached(priority: .userInitiated) { configuredAudio }
    }

    /// `hidePicture`: the app is in the background and the sound goes on.
    /// `restart`: play this URL from this position (seconds) on a new AVPlayer.
    func attach(
        player: AVPlayer, video: Video, audioOnly: Bool,
        hidePicture: @escaping () -> Void = {}, restart: @escaping (URL, Double) -> Void
    ) {
        detach()
        self.player = player
        self.video = video
        self.audioOnly = audioOnly
        self.hidePicture = hidePicture
        self.restart = restart
        wantsPlay = true
        activate()

        let center = NotificationCenter.default
        observers = [
            center.addObserver(
                forName: AVPlayer.rateDidChangeNotification, object: player, queue: .main
            ) { [weak self] note in
                let reason = note.userInfo?[AVPlayer.rateDidChangeReasonKey] as? AVPlayer.RateDidChangeReason
                MainActor.assumeIsolated { self?.rateChanged(reason) }
            },
            center.addObserver(
                forName: AVPlayerItem.failedToPlayToEndTimeNotification, object: player.currentItem, queue: .main
            ) { [weak self] note in
                let error = note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error
                MainActor.assumeIsolated { self?.failed(error) }
            },
        ]
        statusObserver = player.currentItem?.observe(\.status) { [weak self] item, _ in
            guard item.status == .failed else { return }
            let error = item.error
            Task { @MainActor in
                guard let self, self.player?.currentItem === item else { return }
                self.failed(error)
            }
        }
    }

    /// With a `player`, only if that's the one being followed.
    func detach(_ player: AVPlayer? = nil) {
        if let player, player !== self.player { return }
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        statusObserver = nil
        self.player = nil
        video = nil
        hidePicture = {}
        restart = { _, _ in }
        intent = PlaybackIntent()
        broken = false
        recovering = false
    }

    /// The user pressed pause somewhere other than the system player's own button.
    func userPaused() { intent.pausedOnPurpose() }

    /// The user pressed play. A player whose stream was refused can't start again by itself.
    func userPlayed() {
        if broken { recover() }
    }

    // MARK: The player

    private func rateChanged(_ reason: AVPlayer.RateDidChangeReason?) {
        guard let player else { return }
        log.notice("rate \(player.rate) (\(reason?.rawValue ?? "no reason", privacy: .public))")
        if player.rate != 0 {
            wantsPlay = true
            intent.started()
            if sessionLost { activate() }
            // Play pressed in the system player, which doesn't go through `userPlayed`.
            if broken { recover() }
            return
        }
        switch reason {
        case .setRateCalled: wantsPlay = false
        case .audioSessionInterrupted: intent.interrupted()
        case .appBackgrounded:
            intent.pausedByBackgrounding()
            #if !os(macOS)
            if AppLifecycle.isInBackground { continueInBackground() }
            #endif
        default: break
        }
    }

    private func failed(_ error: Error?) {
        guard !broken else { return }
        log.error("stream failed: \(error.map(Self.summary) ?? "no error", privacy: .public)")
        broken = true
        if wantsPlay { recover() }
    }

    /// An error's codes, without its details: those can hold the stream's URL, which has
    /// your IP address in it.
    private static func summary(_ error: Error) -> String {
        let codes = sequence(first: error as NSError) { $0.userInfo[NSUnderlyingErrorKey] as? NSError }
        return codes.prefix(4).map { "\($0.domain) \($0.code)" }.joined(separator: " < ")
    }

    /// Gets a new stream URL and carries on from the same position.
    private func recover() {
        guard !recovering, let player, let video else { return }
        // A download that can't be played won't get better.
        guard (player.currentItem?.asset as? AVURLAsset)?.url.isFileURL != true else { return }
        let seconds = player.currentTime().seconds
        let position = seconds.isFinite && !video.live ? seconds : 0
        recovering = true
        let audioOnly = audioOnly
        Task {
            // iOS suspends the app soon after its sound stops.
            let finished = Self.keepAwake()
            defer { finished() }
            do {
                // Refused again at the same spot, with a new URL: it isn't the URL.
                if let last = lastRecovery, last.videoID == video.id,
                   abs(last.position - position) < 5, Date.now.timeIntervalSince(last.at) < 30 {
                    throw FailedAgain()
                }
                let url = try await AppModel.shared.freshStream(for: video, audioOnly: audioOnly)
                // Stopped, or playing something else by now.
                guard self.player === player else { return }
                lastRecovery = (video.id, position, .now)
                log.notice("carrying on with a new stream at \(Int(position)) s")
                restart(url, position)
            } catch {
                guard self.player === player else { return }
                recovering = false
                log.error("no new stream: \(describe(error), privacy: .public)")
                AppModel.shared.errorMessage = describe(error)
            }
        }
    }

    private struct FailedAgain: LocalizedError {
        var errorDescription: String? { "YouTube stopped sending this video. Try playing it again in a minute." }
    }

    /// Time to finish something in the background; call the result when it's done.
    private static func keepAwake() -> @MainActor () -> Void {
        #if os(macOS)
        return {}
        #else
        var id = UIBackgroundTaskIdentifier.invalid
        let end: @MainActor @Sendable () -> Void = {
            guard id != .invalid else { return }
            UIApplication.shared.endBackgroundTask(id)
            id = .invalid
        }
        id = UIApplication.shared.beginBackgroundTask(withName: "New stream", expirationHandler: end)
        return end
        #endif
    }

    private func activate() {
        #if !os(macOS)
        Self.configuredAudio
        do {
            try AVAudioSession.sharedInstance().setActive(true)
            sessionLost = false
        } catch {
            log.error("audio session: \(error, privacy: .public)")
        }
        #endif
    }

    // MARK: The system

    #if !os(macOS)
    private func observeSystem() {
        on(UIApplication.willResignActiveNotification) { session, _ in
            session.intent.leavingScreen(playing: session.isRunning)
        }
        on(UIApplication.didEnterBackgroundNotification) { session, _ in
            session.log.notice("in the background, playing: \(session.isRunning)")
            session.intent.settled(playing: session.isRunning)
            session.continueInBackground()
        }
        on(UIApplication.didBecomeActiveNotification) { session, _ in session.backOnScreen() }

        // Unplugged headphones and a car that disconnects pause on purpose.
        on(AVAudioSession.routeChangeNotification) { session, info in
            let raw = info?[AVAudioSessionRouteChangeReasonKey] as? UInt
            session.log.notice("audio route changed (\(raw ?? 0))")
            if raw == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
                session.intent.pausedOnPurpose()
            }
        }
        on(AVAudioSession.mediaServicesWereResetNotification) { session, _ in session.mediaServicesReset() }

        if #available(iOS 27, visionOS 27, *) {
            on(AVAudioSession.didBecomeInactiveNotification) { session, info in
                let context = info?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext
                if context?.source != .app { session.interruptionBegan() }
            }
            on(AVAudioSession.resumptionRecommendationNotification) { session, info in
                let context = info?[AVAudioSession.resumptionContextKey] as? AVAudioSession.ResumptionContext
                session.interruptionEnded(shouldResume: context?.recommendation == .shouldResume)
            }
        } else {
            on(AVAudioSession.interruptionNotification) { session, info in
                switch (info?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init) {
                case .began: session.interruptionBegan()
                case .ended:
                    let options = AVAudioSession.InterruptionOptions(
                        rawValue: info?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
                    )
                    session.interruptionEnded(shouldResume: options.contains(.shouldResume))
                default: break
                }
            }
        }
    }

    /// For the life of the app.
    private func on(
        _ name: Notification.Name, _ action: @escaping @MainActor (PlaybackSession, [AnyHashable: Any]?) -> Void
    ) {
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
            let info = note.userInfo
            MainActor.assumeIsolated {
                guard let self, self.player != nil else { return }
                action(self, info)
            }
        }
    }

    private var isRunning: Bool { player.map { $0.rate != 0 } ?? false }

    /// iOS pauses a video that's on screen when the app backgrounds, and since iOS 27 before
    /// it says so. Either way the picture goes and the sound carries on.
    private func continueInBackground() {
        guard let player, player.audiovisualBackgroundPlaybackPolicy == .continuesIfPossible else { return }
        if player.rate != 0 {
            hidePicture()
        } else if intent.restartAfterBackgrounding() {
            hidePicture()
            resume("backgrounding paused it")
        }
    }

    private func backOnScreen() {
        guard let player else { return }
        intent.settled(playing: player.rate != 0)
        if player.audiovisualBackgroundPlaybackPolicy == .continuesIfPossible, intent.restartAfterBackgrounding() {
            // Notification Center or Control Center, closed again.
            resume("paused while covered")
        } else if sessionLost, player.rate != 0 {
            resume("playing without sound")
        }
    }

    private func interruptionBegan() {
        log.notice("audio session taken, playing: \(self.isRunning)")
        sessionLost = true
        if isRunning { intent.interrupted() }
    }

    private func interruptionEnded(shouldResume: Bool) {
        log.notice("audio session can resume: \(shouldResume)")
        if shouldResume, intent.loss == .interruption { resume("interruption over") }
    }

    /// The media server crashed: every player from before is dead.
    private func mediaServicesReset() {
        log.error("media services were reset")
        Self.configureAudio()
        guard let player, let url = (player.currentItem?.asset as? AVURLAsset)?.url else { return }
        guard wantsPlay else {
            broken = true
            return
        }
        let seconds = player.currentTime().seconds
        restart(url, seconds.isFinite && video?.live != true ? seconds : 0)
    }

    private func resume(_ why: String) {
        guard let player else { return }
        log.notice("resuming: \(why, privacy: .public)")
        activate()
        // One that ran on while the session was gone gets its sound back by starting over.
        if player.rate != 0 { player.pause() }
        player.play()
    }
    #endif
}
