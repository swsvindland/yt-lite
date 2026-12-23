import AVFoundation
import MediaPlayer

/// Lock-screen / Control Center / CarPlay Now Playing controls and metadata
/// for whichever AVPlayer is active (video or audio only).
@MainActor
final class NowPlaying {
    static let shared = NowPlaying()

    private weak var player: AVPlayer?
    /// What's playing (video or audio only), for the Apple Watch.
    private(set) var video: Video?
    private var info: [String: Any] = [:]
    private var observations: [NSKeyValueObservation] = []
    private var timeJumped: NSObjectProtocol?
    private var commandsInstalled = false

    func attach(player: AVPlayer, video: Video) {
        detach()
        self.player = player
        self.video = video
        installCommands()
        info = [
            MPMediaItemPropertyTitle: video.title,
            MPMediaItemPropertyArtist: video.channel,
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.audio.rawValue,
            MPNowPlayingInfoPropertyIsLiveStream: video.live,
        ]
        // From the listing until AVPlayer has loaded the playlist.
        if let secs = video.durationSecs, secs > 0 {
            info[MPMediaItemPropertyPlaybackDuration] = Double(secs)
        }
        publish()
        // The lock screen extrapolates the elapsed time from the rate, so it
        // only needs to hear about play/pause/stalls, seeks (from any player
        // UI) and the real duration. No timer: this runs for hours with the
        // screen off.
        let publishSoon: @Sendable () -> Void = { [weak self] in Task { @MainActor in self?.publish() } }
        observations = [player.observe(\.timeControlStatus) { _, _ in publishSoon() }]
        if let item = player.currentItem {
            observations.append(item.observe(\.duration) { _, _ in publishSoon() })
            timeJumped = NotificationCenter.default.addObserver(
                forName: AVPlayerItem.timeJumpedNotification, object: item, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.publish() }
            }
        }
        Task { await loadArtwork(for: video) }
    }

    func detach() {
        observations = []
        if let timeJumped { NotificationCenter.default.removeObserver(timeJumped) }
        timeJumped = nil
        player = nil
        video = nil
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        #if os(macOS)
        MPNowPlayingInfoCenter.default().playbackState = .stopped
        #endif
        #if os(iOS)
        WatchBridge.shared.nowPlayingChanged()
        #endif
    }

    /// Position, duration and whether it's playing (`nil` if nothing is).
    var state: (elapsed: Double, duration: Double, playing: Bool)? {
        guard let player, video != nil else { return nil }
        let duration = player.currentItem?.duration.seconds ?? 0
        return (
            player.currentTime().seconds,
            duration.isFinite && duration > 0 ? duration : Double(video?.durationSecs ?? 0),
            player.rate != 0
        )
    }

    // The Apple Watch's buttons (the same as the Lock Screen's).
    func togglePlay() { _ = run { $0.rate == 0 ? Self.play($0) : Self.pause($0) } }
    func skip(by seconds: Double) { _ = run { $0.skip(by: seconds) } }

    func publish() {
        guard let player else { return }
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = player.currentTime().seconds
        info[MPNowPlayingInfoPropertyPlaybackRate] = Double(player.rate)
        if let duration = player.currentItem?.duration.seconds, duration.isFinite, duration > 0 {
            info[MPMediaItemPropertyPlaybackDuration] = duration
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
        #if os(macOS)
        // The Mac shows Now Playing by this, not by the rate.
        MPNowPlayingInfoCenter.default().playbackState = player.rate != 0 ? .playing : .paused
        #endif
        #if os(iOS)
        WatchBridge.shared.nowPlayingChanged()
        #endif
    }

    private func loadArtwork(for video: Video) async {
        var image: PlatformImage?
        if let url = URL(string: "https://i.ytimg.com/vi/\(video.id)/hqdefault.jpg"),
           let (data, _) = try? await URLSession.shared.data(from: url) {
            image = PlatformImage(data: data)
        }
        // Offline (playing a download): the list's thumbnail is likely cached.
        if image == nil { image = await ThumbnailCache.shared.image(for: video.thumbnailURL, or: video.coverURL) }
        guard let image else { return }
        info[MPMediaItemPropertyArtwork] = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
        publish()
    }

    private func installCommands() {
        guard !commandsInstalled else { return }
        commandsInstalled = true
        let center = MPRemoteCommandCenter.shared()
        center.playCommand.addTarget { [weak self] _ in self?.run(Self.play) ?? .noActionableNowPlayingItem }
        center.pauseCommand.addTarget { [weak self] _ in self?.run(Self.pause) ?? .noActionableNowPlayingItem }
        center.togglePlayPauseCommand.addTarget { [weak self] _ in
            self?.run { $0.rate == 0 ? Self.play($0) : Self.pause($0) } ?? .noActionableNowPlayingItem
        }
        center.skipForwardCommand.preferredIntervals = [15]
        center.skipBackwardCommand.preferredIntervals = [15]
        center.skipForwardCommand.addTarget { [weak self] _ in self?.run { $0.skip(by: 15) } ?? .noActionableNowPlayingItem }
        center.skipBackwardCommand.addTarget { [weak self] _ in self?.run { $0.skip(by: -15) } ?? .noActionableNowPlayingItem }
        center.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let event = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            return self?.run { $0.seek(to: CMTime(seconds: event.positionTime, preferredTimescale: 600)) }
                ?? .noActionableNowPlayingItem
        }
    }

    private static func play(_ player: AVPlayer) {
        player.play()
        PlaybackSession.shared.userPlayed()
    }

    private static func pause(_ player: AVPlayer) {
        PlaybackSession.shared.userPaused()
        player.pause()
    }

    private func run(_ action: (AVPlayer) -> Void) -> MPRemoteCommandHandlerStatus {
        guard let player else { return .noActionableNowPlayingItem }
        action(player)
        publish()
        return .success
    }
}

extension AVPlayer {
    func skip(by seconds: Double) {
        let target = max(0, currentTime().seconds + seconds)
        seek(to: CMTime(seconds: target, preferredTimescale: 600))
    }
}
