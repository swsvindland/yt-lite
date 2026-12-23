import AVFoundation
import Observation

/// Audio-only playback (podcast mode): the HLS audio-only rendition, or a
/// download with its picture turned off, so no video is decoded. Keeps
/// playing with the screen off. Shown as a mini player on the phone and as
/// Now Playing in CarPlay.
@Observable
@MainActor
final class AudioPlayer {
    static let shared = AudioPlayer()

    private(set) var current: Video?
    private(set) var isPlaying = false
    private(set) var elapsed: Double = 0
    private(set) var duration: Double = 0
    /// The full player (`AudioPlayerSheet`) is open.
    var showsPlayer = false

    @ObservationIgnored private var player: AVPlayer?
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var rateObserver: NSKeyValueObservation?
    @ObservationIgnored private var tracksObserver: NSKeyValueObservation?

    init() {
        // The mini player's clock only runs while someone can see it, not for
        // hours of listening with the screen off.
        // (A Mac app stays on screen behind other windows: its clock always runs.)
        guard let foreground = AppLifecycle.willEnterForeground else { return }
        let center = NotificationCenter.default
        center.addObserver(forName: AppLifecycle.didEnterBackground, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.stopClock() }
        }
        center.addObserver(forName: foreground, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let player = self.player else { return }
                self.tick(player.currentTime())
                self.startClock()
            }
        }
    }

    /// `start`: resume point (seconds).
    func play(url: URL, video: Video, start: Double = 0) {
        let showsPlayer = showsPlayer
        stop()
        self.showsPlayer = showsPlayer
        let item = AVPlayerItem(url: url)
        // Only matters if the core had to return the master playlist (no
        // audio-only rendition): take its smallest variant.
        item.preferredPeakBitRate = 1
        if url.isFileURL {
            // A downloaded video: just its sound.
            tracksObserver = item.observe(\.tracks, options: [.initial]) { item, _ in
                DispatchQueue.main.async { item.setVideoEnabled(false) }
            }
        }
        let player = AVPlayer(playerItem: item)
        player.audiovisualBackgroundPlaybackPolicy = .continuesIfPossible
        if start > 0 {
            player.seek(to: CMTime(seconds: start, preferredTimescale: 600))
        }
        self.player = player
        current = video
        elapsed = start
        duration = Double(video.durationSecs ?? 0)
        startClock()
        rateObserver = player.observe(\.rate, options: [.new]) { [weak self] player, _ in
            let playing = player.rate != 0
            Task { @MainActor in self?.isPlaying = playing }
        }
        PlaybackSession.shared.attach(player: player, video: video, audioOnly: true) { [weak self] url, position in
            self?.play(url: url, video: video, start: position)
        }
        NowPlaying.shared.attach(player: player, video: video)
        PlaybackProgress.shared.attach(player: player, video: video)
        player.play()
    }

    /// Seeks if `videoID` is what's playing.
    func seekIfPlaying(videoID: String, to secs: Double) -> Bool {
        guard current?.id == videoID, let player else { return false }
        let at = CMTime(seconds: secs, preferredTimescale: 600)
        player.seek(to: at, toleranceBefore: .zero, toleranceAfter: .zero)
        tick(at)
        return true
    }

    func togglePlay() {
        guard let player else { return }
        if player.rate == 0 {
            player.play()
            PlaybackSession.shared.userPlayed()
        } else {
            PlaybackSession.shared.userPaused()
            player.pause()
        }
    }

    func skip(_ seconds: Double) {
        player?.skip(by: seconds)
    }

    func seek(to secs: Double) {
        guard duration > 0 else { return }
        elapsed = min(max(secs, 0), duration)
        player?.seek(to: CMTime(seconds: elapsed, preferredTimescale: 600))
    }

    func stop() {
        if let player {
            PlaybackProgress.shared.detach(player)
            PlaybackSession.shared.detach(player)
        }
        stopClock()
        rateObserver = nil
        tracksObserver = nil
        player?.pause()
        if player != nil { NowPlaying.shared.detach() }
        player = nil
        current = nil
        isPlaying = false
        elapsed = 0
        showsPlayer = false
    }

    /// Keeps `elapsed` and `duration` current for the mini player, once a
    /// second (AVPlayer also calls on seeks and play/pause).
    private func startClock() {
        guard let player, timeObserver == nil, !AppLifecycle.isInBackground else { return }
        timeObserver = player.addPeriodicTimeObserver(
            forInterval: CMTime(seconds: 1, preferredTimescale: 600), queue: .main
        ) { [weak self] time in
            MainActor.assumeIsolated { self?.tick(time) }
        }
    }

    private func stopClock() {
        if let timeObserver, let player { player.removeTimeObserver(timeObserver) }
        timeObserver = nil
    }

    private func tick(_ time: CMTime) {
        elapsed = time.seconds
        if let d = player?.currentItem?.duration.seconds, d.isFinite, d > 0 {
            duration = d
        }
    }
}
