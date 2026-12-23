import AVFoundation
#if os(iOS)
import AVKit
import UIKit

/// Presents the system player modally (so its ✕ button dismisses it), with
/// Picture in Picture, AirPlay, lock-screen controls and, if enabled in
/// Settings, audio that keeps playing when the phone locks or the app goes to
/// the background.
@MainActor
final class PlayerPresenter: NSObject, AVPlayerViewControllerDelegate {
    static let shared = PlayerPresenter()

    /// The controller currently showing (or in Picture in Picture).
    private var current: AVPlayerViewController?
    /// The player while detached from the controller in the background.
    private var backgroundPlayer: AVPlayer?
    private var inPictureInPicture = false
    /// The video the current controller (or background player) plays.
    private var videoID: String?
    private var warm = false

    override init() {
        super.init()
        NotificationCenter.default.addObserver(
            self, selector: #selector(willEnterForeground),
            name: UIApplication.willEnterForegroundNotification, object: nil
        )
    }

    func present(_ item: PlayItem, backgroundPlayback: Bool) {
        stop()
        let player = makePlayer(item, url: item.url, backgroundPlayback: backgroundPlayback)
        if item.start > 0 {
            let at = CMTime(seconds: item.start, preferredTimescale: 600)
            if item.exactStart {
                player.seek(to: at, toleranceBefore: .zero, toleranceAfter: .zero)
            } else {
                player.seek(to: at)
            }
        }
        let controller = AVPlayerViewController()
        controller.player = player
        controller.allowsPictureInPicturePlayback = true
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        controller.updatesNowPlayingInfoCenter = false
        controller.delegate = self
        controller.modalPresentationStyle = .fullScreen
        current = controller
        videoID = item.video.id
        follow(player, item, backgroundPlayback: backgroundPlayback)

        // Playing as the screen slides up, not once it has: the first picture is there
        // sooner than the animation ends.
        presentOnTop(controller) { player.play() }
    }

    /// Loads the system player before it's first needed, which otherwise holds up the first
    /// video after launch. Waits for a moment when nothing is being scrolled.
    func warmUp() {
        guard current == nil, !warm else { return }
        RunLoop.main.perform(inModes: [.default]) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.current == nil, !self.warm else { return }
                self.warm = true
                let controller = AVPlayerViewController()
                controller.player = AVPlayer()
                controller.loadViewIfNeeded()
            }
        }
    }

    private func makePlayer(_ item: PlayItem, url: URL, backgroundPlayback: Bool) -> AVPlayer {
        let playerItem = AVPlayerItem(url: url)
        // Cap the HLS variant; width allows up to 2:1 frames.
        playerItem.preferredMaximumResolution = CGSize(width: item.maxHeight * 2, height: item.maxHeight)
        let player = AVPlayer(playerItem: playerItem)
        player.audiovisualBackgroundPlaybackPolicy = backgroundPlayback ? .continuesIfPossible : .pauses
        return player
    }

    private func follow(_ player: AVPlayer, _ item: PlayItem, backgroundPlayback: Bool) {
        NowPlaying.shared.attach(player: player, video: item.video)
        PlaybackProgress.shared.attach(player: player, video: item.video)
        PlaybackSession.shared.attach(
            player: player, video: item.video, audioOnly: false,
            hidePicture: { [weak self] in self?.hidePicture() },
            restart: { [weak self] url, position in
                self?.restart(item, url: url, at: position, backgroundPlayback: backgroundPlayback)
            }
        )
    }

    /// The same video on a new player, in the same place: the screen, Picture in Picture or
    /// the background.
    private func restart(_ item: PlayItem, url: URL, at position: Double, backgroundPlayback: Bool) {
        guard let controller = current else { return }
        let hidden = backgroundPlayer != nil
        let player = makePlayer(item, url: url, backgroundPlayback: backgroundPlayback)
        if position > 0 { player.seek(to: CMTime(seconds: position, preferredTimescale: 600)) }
        backgroundPlayer = nil
        controller.player = player
        if hidden { hidePicture() }
        follow(player, item, backgroundPlayback: backgroundPlayback)
        player.play()
    }

    /// Presents on the frontmost screen. One on its way out (the Details sheet closes
    /// as its Play or a timestamp starts the video) can't present: wait until it's gone.
    /// `starting` runs as it does.
    private func presentOnTop(_ controller: UIViewController, starting: @escaping () -> Void) {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard var top = scenes.flatMap(\.windows).first(where: \.isKeyWindow)?.rootViewController else { return }
        while let presented = top.presentedViewController {
            if presented.isBeingDismissed {
                let retry: () -> Void = { [weak self] in
                    guard self?.current === controller else { return }
                    self?.presentOnTop(controller, starting: starting)
                }
                // `animate` returns false (and never calls back) when it can't follow the transition.
                if presented.transitionCoordinator?.animate(alongsideTransition: nil, completion: { _ in retry() }) != true {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1, execute: retry)
                }
                return
            }
            top = presented
        }
        top.present(controller, animated: true)
        starting()
    }

    func stop() {
        if let player = current?.player ?? backgroundPlayer {
            PlaybackProgress.shared.detach(player)
            PlaybackSession.shared.detach(player)
        }
        current?.player?.pause()
        backgroundPlayer?.pause()
        if current != nil { NowPlaying.shared.detach() }
        current?.dismiss(animated: false)
        current = nil
        backgroundPlayer = nil
        videoID = nil
    }

    /// Seeks if `videoID` is what's playing (on screen, in Picture in Picture or in
    /// the background). A player left over after Picture in Picture was closed doesn't
    /// count: nobody would see the seek.
    func seekIfPlaying(videoID: String, to secs: Double) -> Bool {
        let active = inPictureInPicture || backgroundPlayer != nil || current?.presentingViewController != nil
        guard self.videoID == videoID, active, let player = current?.player ?? backgroundPlayer else { return false }
        player.seek(to: CMTime(seconds: secs, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        return true
    }

    private func topViewController() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        var top = scenes.flatMap(\.windows).first(where: \.isKeyWindow)?.rootViewController
        while let presented = top?.presentedViewController {
            top = presented
        }
        return top
    }

    // MARK: Background playback

    /// iOS pauses a video whose layer is on screen when the app backgrounds.
    /// Detaching the player from the view keeps the audio going (Picture in
    /// Picture handles itself). Nobody sees the picture meanwhile, so the HLS
    /// stream drops to its smallest variant instead of downloading (and
    /// decoding) 1080p for hours with the screen off, and a download's
    /// picture is turned off. `PlaybackSession` decides when.
    private func hidePicture() {
        guard let controller = current, !inPictureInPicture, let player = controller.player else { return }
        backgroundPlayer = player
        controller.player = nil
        player.currentItem?.preferredPeakBitRate = 1
        player.currentItem?.setVideoEnabled(false)
    }

    @objc private func willEnterForeground() {
        guard let player = backgroundPlayer, let controller = current else { return }
        player.currentItem?.preferredPeakBitRate = 0
        player.currentItem?.setVideoEnabled(true)
        // Without a seek AVPlayer plays out the low-res minutes it buffered first.
        player.seek(to: player.currentTime(), toleranceBefore: .zero, toleranceAfter: .zero)
        controller.player = player
        backgroundPlayer = nil
    }

    // MARK: AVPlayerViewControllerDelegate

    nonisolated func playerViewController(
        _ controller: AVPlayerViewController,
        willEndFullScreenPresentationWithAnimationCoordinator coordinator: UIViewControllerTransitionCoordinator
    ) {
        // ✕ tapped: stop unless Picture in Picture is taking over.
        coordinator.animate(alongsideTransition: nil) { context in
            guard !context.isCancelled else { return }
            Task { @MainActor in
                if controller.presentingViewController == nil, !self.inPictureInPicture {
                    if let player = controller.player {
                        PlaybackProgress.shared.detach(player)
                        PlaybackSession.shared.detach(player)
                    }
                    controller.player?.pause()
                    if self.current === controller {
                        self.current = nil
                        self.videoID = nil
                        NowPlaying.shared.detach()
                    }
                }
            }
        }
    }

    nonisolated func playerViewControllerWillStartPictureInPicture(_ controller: AVPlayerViewController) {
        Task { @MainActor in self.inPictureInPicture = true }
    }

    nonisolated func playerViewControllerDidStopPictureInPicture(_ controller: AVPlayerViewController) {
        Task { @MainActor in self.inPictureInPicture = false }
    }

    /// Picture in Picture "back to app" button: show the full player again.
    nonisolated func playerViewController(
        _ controller: AVPlayerViewController,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void
    ) {
        Task { @MainActor in
            guard controller.presentingViewController == nil, let top = self.topViewController() else {
                completionHandler(true)
                return
            }
            top.present(controller, animated: true) { completionHandler(true) }
        }
    }
}

#endif

extension AVPlayerItem {
    /// Turns a downloaded file's picture on or off (streams have no tracks
    /// to switch: HLS variants are chosen by bitrate instead).
    func setVideoEnabled(_ enabled: Bool) {
        for track in tracks where track.assetTrack?.mediaType == .video {
            track.isEnabled = enabled
        }
    }
}
