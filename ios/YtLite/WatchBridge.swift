#if os(iOS)
import UIKit
import WatchConnectivity

/// The phone's side of the Apple Watch app (`WatchLink`): tells the watch what's playing,
/// and does what its buttons ask. Whatever is playing (video or audio only) is controlled
/// through `NowPlaying`, like the Lock Screen.
@MainActor
final class WatchBridge: NSObject, WCSessionDelegate {
    static let shared = WatchBridge()

    private var lastSent: WatchLink.State?

    /// From the app's init. (iPad has no watch: nothing happens there.)
    func activate() {
        guard WCSession.isSupported() else { return }
        WCSession.default.delegate = self
        WCSession.default.activate()
    }

    /// From `NowPlaying`: play/pause, a seek, a new video, or stopped.
    func nowPlayingChanged() {
        guard WCSession.isSupported() else { return }
        let session = WCSession.default
        // (Reachable means the watch app is open, even where `isWatchAppInstalled` lags, as
        // when it was installed on the watch directly.)
        guard session.activationState == .activated, session.isPaired,
              session.isWatchAppInstalled || session.isReachable else { return }
        let state = Self.currentState()
        // Elapsed alone changing (the clock) isn't news: the watch runs it on.
        if let lastSent, lastSent.nowPlaying?.videoId == state.nowPlaying?.videoId,
           lastSent.nowPlaying?.playing == state.nowPlaying?.playing,
           abs((lastSent.nowPlaying?.elapsed(at: .now) ?? 0) - (state.nowPlaying?.elapsed ?? 0)) < 2,
           lastSent.nowPlaying?.duration == state.nowPlaying?.duration {
            return
        }
        lastSent = state
        let data = WatchLink.encode(state)
        try? session.updateApplicationContext([WatchLink.contextKey: data])
        if session.isReachable {
            session.sendMessageData(data, replyHandler: nil, errorHandler: nil)
        }
    }

    static func currentState() -> WatchLink.State {
        guard let video = NowPlaying.shared.video, let now = NowPlaying.shared.state else {
            return WatchLink.State(nowPlaying: nil)
        }
        return WatchLink.State(nowPlaying: WatchLink.NowPlaying(
            videoId: video.id,
            title: video.title,
            channel: video.channel,
            playing: now.playing,
            elapsed: now.elapsed.isFinite ? now.elapsed : 0,
            duration: now.duration.isFinite ? now.duration : 0,
            live: video.live,
            at: .now
        ))
    }

    private func handle(_ command: WatchLink.Command) async -> WatchLink.Reply {
        var failure: String?
        var library: WatchLink.Library?
        switch command {
        case .togglePlay:
            NowPlaying.shared.togglePlay()
        case .skip(let seconds):
            NowPlaying.shared.skip(by: seconds)
        case .stop:
            AudioPlayer.shared.stop()
            PlayerPresenter.shared.stop()
        case .play(let id, let audioOnly):
            let model = AppModel.shared
            if let video = await model.videos(ids: [id])?.first {
                // Video needs the app on screen to present the player.
                let onScreen = UIApplication.shared.applicationState == .active
                let audio = !onScreen || (audioOnly ?? model.audioOnly)
                do {
                    try await model.start(video, audioOnly: audio)
                } catch {
                    failure = describe(error)
                }
            } else {
                failure = "That video isn't on your iPhone anymore."
            }
        case .refresh:
            library = await Self.library()
        }
        lastSent = Self.currentState()
        return WatchLink.Reply(state: lastSent!, library: library, error: failure)
    }

    private static func library() async -> WatchLink.Library {
        func item(_ video: Video) -> WatchLink.Item {
            WatchLink.Item(
                id: video.id, title: video.title, channel: video.channel,
                durationSecs: video.durationSecs, progress: video.progress,
                downloaded: video.offline == .saved || video.offline == .smart
            )
        }
        let recent = (try? await AppModel.shared.history()) ?? []
        let downloads = (try? await DownloadManager.shared.downloads()) ?? []
        return WatchLink.Library(
            recent: recent.prefix(15).map(item),
            downloads: downloads.filter { $0.state == .done }.prefix(20).map { item($0.video) }
        )
    }

    // MARK: WCSessionDelegate

    nonisolated func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        Task { @MainActor in self.nowPlayingChanged() }
    }

    nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}

    /// The watch app opened (or closed): bring it up to date.
    nonisolated func sessionReachabilityDidChange(_ session: WCSession) {
        Task { @MainActor in
            self.lastSent = nil
            self.nowPlayingChanged()
        }
    }

    /// Switched to another watch.
    nonisolated func sessionDidDeactivate(_ session: WCSession) {
        session.activate()
    }

    nonisolated func session(
        _ session: WCSession, didReceiveMessageData data: Data, replyHandler: @escaping (Data) -> Void
    ) {
        guard let command = WatchLink.decode(WatchLink.Command.self, from: data) else {
            replyHandler(Data())
            return
        }
        Task { @MainActor in
            replyHandler(WatchLink.encode(await self.handle(command)))
        }
    }
}
#endif
