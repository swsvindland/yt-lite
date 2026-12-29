import Foundation
import Network
import Observation
import os

/// A video ready for the player.
struct PlayItem: Identifiable {
    let id: String
    let url: URL
    let video: Video
    let maxHeight: Int
    /// Resume point (seconds), or 0.
    let start: Double
    /// `start` is a timestamp from the description: seek exactly, not to the nearest
    /// HLS segment (several seconds off).
    var exactStart = false
}

/// Owns the Rust core (`YtLite`). Every core call is blocking, so it runs on
/// a background task via `background { }`. Shared by the phone UI and CarPlay.
@Observable
@MainActor
final class AppModel {
    static let shared = AppModel()

    private(set) var core: YtLite?
    var signedIn = false
    var signingIn = false
    var resolving = false
    var errorMessage: String?
    /// The phone's and iPad's Details sheet (long-press → Details) shows this video.
    var detailsVideo: Video?
    /// Bumped when watched state or progress changes. CarPlay re-renders on it.
    var watchedVersion = 0 { didSet { syncLists() } }
    /// `watchedVersion` while the phone's screen shows the app: its lists
    /// reload on this, not on every pause and progress save while you listen
    /// with the screen off. Coming back reloads once if anything changed.
    private(set) var listsVersion = 0
    /// The app's window is in the foreground (RootView keeps this current).
    var onScreen = false { didSet { syncLists() } }
    /// Set if the iOS Keychain can't store the sign-in token.
    var credentialProblem: String?
    private var checkingSignIn = false

    var maxHeight: Int = UserDefaults.standard.object(forKey: "maxHeight") as? Int ?? 1080 {
        didSet { UserDefaults.standard.set(maxHeight, forKey: "maxHeight") }
    }

    /// Keep playing (as audio) when the phone locks or the app is in the background.
    var backgroundPlayback: Bool = UserDefaults.standard.object(forKey: "backgroundPlayback") as? Bool ?? true {
        didSet { UserDefaults.standard.set(backgroundPlayback, forKey: "backgroundPlayback") }
    }

    /// Play only the audio track by default (podcasts).
    var audioOnly: Bool = UserDefaults.standard.bool(forKey: "audioOnly") {
        didSet { UserDefaults.standard.set(audioOnly, forKey: "audioOnly") }
    }

    var hideWatched: Bool = UserDefaults.standard.bool(forKey: "hideWatched") {
        didSet {
            UserDefaults.standard.set(hideWatched, forKey: "hideWatched")
            watchedVersion += 1
        }
    }

    /// Leave mass-produced channels out of For you, Explore and Search.
    var hideLowEffort: Bool = UserDefaults.standard.object(forKey: "hideLowEffort") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(hideLowEffort, forKey: "hideLowEffort")
            core?.setHideLowEffort(hide: hideLowEffort)
            watchedVersion += 1
        }
    }

    /// Bumped when you subscribe to or unsubscribe from a channel.
    private(set) var subscriptionsVersion = 0

    /// The list the playing video was started from: Vision Pro's watch window shows what
    /// comes after it as Up next.
    private(set) var playedFrom: [Video] = []

    init() {
        do {
            let root = try Self.dataDirectory()
            let core = try YtLite(
                rootDir: root.path,
                clientId: Secrets.googleClientId,
                clientSecret: Secrets.googleClientSecret
            )
            core.setHideLowEffort(hide: hideLowEffort)
            self.core = core
            CloudSync.shared.attach(core)
            watchNetwork(core)
            Task { await checkSignIn() }
            #if DEBUG
            playFirstForScreenshot()
            #endif
        } catch {
            errorMessage = "Couldn't start: \(describe(error))"
        }
    }

    /// `Application Support/yt-lite`: the core's config, database and cache (and iCloud
    /// sync's state, `CloudStore`).
    nonisolated static func dataDirectory() throws -> URL {
        let root = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        ).appendingPathComponent("yt-lite", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        return root
    }

    /// The core keeps its connections to YouTube open for the next tap. They're gone once
    /// the device leaves the network they were made on, or slept.
    private func watchNetwork(_ core: YtLite) {
        // "": not known yet. nil: no network.
        let last = OSAllocatedUnfairLock<String?>(initialState: "")
        network.pathUpdateHandler = { path in
            let now = path.status == .satisfied ? path.availableInterfaces.first?.name : nil
            let before = last.withLock { last in
                defer { last = now }
                return last
            }
            if now != nil, before != "", now != before { core.networkChanged() }
        }
        network.start(queue: DispatchQueue(label: "yt-lite.network", qos: .utility))
    }
    @ObservationIgnored private let network = NWPathMonitor()

    /// Also run when the app becomes active: if CarPlay launched it while the
    /// phone was locked, the Keychain couldn't be read then.
    func checkSignIn() async {
        // Launch asks twice at once (init and the window becoming active): the keychain
        // probe writes and deletes one item, so two at a time trip over each other.
        guard let core, !signingIn, !checkingSignIn else { return }
        checkingSignIn = true
        defer { checkingSignIn = false }
        signedIn = (try? await background { core.isSignedIn() }) ?? false
        credentialProblem = try? await background { core.credentialStoreProblem() }
    }

    var hasGoogleClient: Bool { core?.hasGoogleClient() ?? false }

    private func syncLists() {
        if onScreen && listsVersion != watchedVersion { listsVersion = watchedVersion }
    }

    func videos(_ feed: Feed) async throws -> [Video] {
        guard let core else { return [] }
        let hide = hideWatched
        return try await background { try core.videos(feed: feed, hideWatched: hide) }
    }

    /// Videos played or marked watched, most recent first.
    func history() async throws -> [Video] {
        guard let core else { return [] }
        return try await background { try core.history() }
    }

    /// Also unmarks it watched and forgets its resume point.
    func removeFromHistory(_ video: Video) {
        guard let core else { return }
        Task {
            try? await background { try core.removeFromHistory(id: video.id) }
            watchedVersion += 1
        }
    }

    func clearHistory() {
        guard let core else { return }
        Task {
            try? await background { try core.clearHistory() }
            watchedVersion += 1
        }
    }

    /// `videos` as the cache has them now (watched state, progress), by id. Explore, Search
    /// and channel pages keep their own lists: put these in with `updated(with:)`, which
    /// leaves alone what the list has gained or lost since.
    func latest(_ videos: [Video]) async -> [String: Video] {
        let fresh = await self.videos(ids: videos.map(\.id)) ?? []
        return Dictionary(fresh.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    func refresh(_ feed: Feed) async throws {
        guard let core else { return }
        // The core signs out when Google rejects the saved sign-in. Say so: the list still
        // loads, but nothing new comes from your YouTube account any more.
        defer { if signedIn && onScreen { Task { await noticeSignOut() } } }
        _ = try await background { try core.refresh(feed: feed) }
    }

    private func noticeSignOut() async {
        guard let core, let still = try? await background({ core.isSignedIn() }), !still, signedIn else { return }
        signedIn = false
        errorMessage = "Google ended your YouTube sign-in. Sign in again in Settings to keep your subscriptions up to date."
    }

    /// Show these at once, then take out `massProduced(in:)`: checking the channels takes a
    /// request for each new one, and few turn out to be mass-produced.
    func search(_ query: String) async throws -> [Video] {
        guard let core else { return [] }
        return try await background { try core.searchUnvetted(query: query) }
    }

    /// As `search`.
    func explore(topic: Int) async throws -> [Video] {
        guard let core else { return [] }
        return try await background { try core.exploreUnvetted(topic: UInt32(topic)) }
    }

    /// The ids of those to leave out of Explore and Search (none if that's off in Settings).
    func massProduced(in videos: [Video]) async -> Set<String> {
        guard let core, !videos.isEmpty else { return [] }
        let ids = videos.map(\.id)
        return Set((try? await background { try core.massProduced(ids: ids) }) ?? [])
    }

    var exploreTopics: [String] { core?.exploreTopics() ?? [] }

    /// `ids` as they are now (watched, progress), for lists kept here.
    func videos(ids: [String]) async -> [Video]? {
        guard let core, !ids.isEmpty else { return nil }
        return try? await background { try core.videosById(ids: ids) }
    }

    // MARK: Channels

    /// A channel's header, About panel and newest videos.
    func channel(_ id: String) async throws -> ChannelPage {
        guard let core else { throw FfiError.Failed(reason: errorMessage ?? "yt-lite didn't start") }
        return try await background { try core.channel(id: id) }
    }

    func channelVideos(_ channel: Channel, after continuation: String) async throws -> ChannelVideos {
        guard let core else { return ChannelVideos(videos: [], continuation: nil) }
        let id = channel.id, title = channel.title
        return try await background {
            try core.channelVideos(id: id, title: title, continuation: continuation)
        }
    }

    func searchChannels(_ query: String) async throws -> [Channel] {
        guard let core else { return [] }
        return try await background { try core.searchChannels(query: query) }
    }

    /// The channels you subscribe to (kept in yt-lite), by name.
    func subscriptions() async throws -> [Channel] {
        guard let core else { return [] }
        return try await background { try core.subscriptions() }
    }

    /// Subscribes or unsubscribes in yt-lite (never on your YouTube account).
    func setSubscribed(_ channel: Channel, _ subscribed: Bool) {
        guard let core else { return }
        Task {
            do {
                try await background {
                    if subscribed {
                        try core.subscribe(channel: channel)
                    } else {
                        try core.unsubscribe(id: channel.id)
                    }
                }
            } catch {
                errorMessage = describe(error)
            }
            subscriptionsVersion += 1
        }
    }

    /// Records from iCloud changed something here (`CloudSync`): lists reload, and channels
    /// subscribed to on another device get their videos fetched for Subscriptions (once per
    /// burst: a first sync arrives in many batches).
    func syncedFromCloud(subscriptions: UInt32, videos: UInt32) {
        if subscriptions > 0 {
            subscriptionsVersion += 1
            syncedSubscriptionsRefresh?.cancel()
            syncedSubscriptionsRefresh = Task {
                try? await Task.sleep(for: .seconds(3))
                guard !Task.isCancelled else { return }
                try? await refresh(.subscriptions)
                watchedVersion += 1
            }
        }
        if videos > 0 { watchedVersion += 1 }
    }
    @ObservationIgnored private var syncedSubscriptionsRefresh: Task<Void, Never>?

    func setWatched(_ video: Video, _ watched: Bool) {
        guard let core else { return }
        Task {
            try? await background { try core.setWatched(id: video.id, watched: watched) }
            watchedVersion += 1
        }
    }

    /// `audioOnly: nil` uses the Settings default. Resumes where the video
    /// was stopped unless `fromStart`.
    func play(
        _ video: Video, audioOnly: Bool? = nil, fromStart: Bool = false, startAt: Double? = nil,
        from list: [Video]? = nil
    ) {
        if let list { playedFrom = list }
        let wantAudio = audioOnly ?? self.audioOnly
        // The player isn't presented under a sheet.
        detailsVideo = nil
        if !wantAudio { AudioPlayer.shared.showsPlayer = false }
        Task {
            do {
                try await start(video, audioOnly: wantAudio, fromStart: fromStart, startAt: startAt)
            } catch {
                errorMessage = describe(error)
            }
        }
    }

    /// Resolves and starts playback. Throws rather than showing the alert,
    /// so CarPlay can show its own. The video counts as watched once it has
    /// played to the end (`PlaybackProgress`).
    /// `startAt` (seconds) overrides the resume point: a timestamp in the description.
    func start(_ video: Video, audioOnly: Bool, fromStart: Bool = false, startAt: Double? = nil) async throws {
        guard let core, !resolving else { return }
        resolving = true
        defer { resolving = false }
        let maxHeight = maxHeight
        let playable = try await background {
            try core.play(id: video.id, maxHeight: UInt32(maxHeight), audioOnly: audioOnly, fromStart: fromStart)
        }
        guard let url = URL(string: playable.url) else { return }
        let startSecs = startAt ?? playable.startSecs
        if playable.audioOnly {
            PlayerPresenter.shared.stop()
            AudioPlayer.shared.play(url: url, video: video, start: startSecs)
        } else {
            AudioPlayer.shared.stop()
            PlayerPresenter.shared.present(
                PlayItem(
                    id: video.id, url: url, video: video, maxHeight: maxHeight, start: startSecs,
                    exactStart: startAt != nil
                ),
                backgroundPlayback: backgroundPlayback
            )
        }
        // The core marked it played: History moves it to the top.
        watchedVersion += 1
    }

    /// A new stream URL for the video that's playing: YouTube's stop working after about 6
    /// hours, or when the phone changes networks (`PlaybackSession`).
    func freshStream(for video: Video, audioOnly: Bool) async throws -> URL {
        guard let core else { throw FfiError.Failed(reason: errorMessage ?? "yt-lite didn't start") }
        let maxHeight = maxHeight
        let playable = try await background {
            try core.play(id: video.id, maxHeight: UInt32(maxHeight), audioOnly: audioOnly, fromStart: false)
        }
        guard let url = URL(string: playable.url) else { throw URLError(.badURL) }
        return url
    }

    /// A timestamp in a video's description: seeks there if this video is playing,
    /// or plays it (the picture, not audio only) from there.
    func seek(_ video: Video, to secs: Double) {
        if PlayerPresenter.shared.seekIfPlaying(videoID: video.id, to: secs)
            || AudioPlayer.shared.seekIfPlaying(videoID: video.id, to: secs) {
            return
        }
        play(video, audioOnly: false, startAt: secs)
    }

    /// Views, likes, estimated dislikes, the date and the description. The core keeps
    /// them for 10 minutes.
    func videoInfo(_ id: String) async throws -> VideoInfo {
        guard let core else { throw FfiError.Failed(reason: errorMessage ?? "yt-lite didn't start") }
        return try await background { try core.videoInfo(id: id) }
    }

    /// Saves a resume point, or marks the video watched once it's finished.
    /// `refresh` reloads the lists so their progress bars catch up.
    func saveProgress(_ video: Video, position: Double, duration: Double?, refresh: Bool) {
        guard let core else { return }
        Task {
            try? await background {
                try core.saveProgress(id: video.id, positionSecs: position, durationSecs: duration)
            }
            if refresh { watchedVersion += 1 }
        }
    }

    func signIn() {
        guard let core, !signingIn else { return }
        if let credentialProblem {
            errorMessage = "Can't save the sign-in: \(credentialProblem)"
            return
        }
        signingIn = true
        Task {
            defer { signingIn = false }
            do {
                let pending = try await background { try core.startSignIn() }
                guard let url = URL(string: pending.url()) else { return }
                let session = WebAuth.start(url: url) { pending.cancel() }
                defer { session.cancel() }
                try await background { try core.finishSignIn(signIn: pending) }
                signedIn = true
            } catch let error as FfiError {
                if case .Failed(let message) = error, message.contains("cancelled") { return }
                errorMessage = describe(error)
            } catch {
                errorMessage = describe(error)
            }
        }
    }

    func signOut() {
        guard let core else { return }
        Task {
            try? await background { try core.signOut() }
            signedIn = false
        }
    }
}

#if DEBUG
extension AppModel {
    /// Screenshots: `-ScreenshotPlayFirst YES` plays the first Explore video at launch
    /// (add `-audioOnly YES` to listen).
    fileprivate func playFirstForScreenshot() {
        guard UserDefaults.standard.bool(forKey: "ScreenshotPlayFirst") else { return }
        Task {
            // Give the window a moment to come up (Vision Pro's watch window opens from it).
            try? await Task.sleep(for: .seconds(2))
            guard let list = try? await explore(topic: 0), let first = list.first else { return }
            play(first, from: list)
        }
    }
}
#endif

/// Runs blocking work off the main actor.
func background<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
    try await Task.detached(priority: .userInitiated) { try work() }.value
}

/// A readable message for errors from the Rust core (UniFFI's default
/// description is the debug form).
func describe(_ error: Error) -> String {
    switch error as? FfiError {
    case .NotSignedIn: "Sign in with Google in Settings to load your subscriptions."
    case .Failed(let message): message
    case nil: error.localizedDescription
    }
}

extension Video: Identifiable {}

extension Video {
    /// 320×180, about 12 KB: small pictures. Every video has one.
    var thumbnailURL: URL? { URL(string: "https://i.ytimg.com/vi/\(id)/mqdefault.jpg") }

    /// 640×360 (in a 4:3 frame), about 30 KB: cards, which are some 1,100 pixels wide on a
    /// phone. Old low-resolution videos don't have one.
    var coverURL: URL? { URL(string: "https://i.ytimg.com/vi_webp/\(id)/sddefault.webp") }

    var durationText: String? {
        if live { return "LIVE" }
        guard let secs = durationSecs, secs > 0 else { return nil }
        let h = secs / 3600, m = (secs % 3600) / 60, s = secs % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    var ageText: String { Self.relative(published) }

    /// "watched 2 hours ago" (History).
    var watchedText: String? { lastPlayed.map { "watched \(Self.relative($0))" } }

    /// The symbol on a downloaded (or downloading) video's thumbnail.
    var offlineBadge: String? {
        switch offline {
        case .saved, .smart: "arrow.down.circle.fill"
        case .queued: "arrow.down.circle"
        case .failed: "exclamationmark.circle"
        case .no: nil
        }
    }

    /// One for every card (they're costly to create).
    private static let relativeFormatter: RelativeDateTimeFormatter = {
        let formatter = RelativeDateTimeFormatter()
        formatter.unitsStyle = .full
        return formatter
    }()

    private static func relative(_ unix: Int64) -> String {
        relativeFormatter.localizedString(for: Date(timeIntervalSince1970: TimeInterval(unix)), relativeTo: .now)
    }
}

extension [Video] {
    func updated(with latest: [String: Video]) -> [Video] {
        map { latest[$0.id] ?? $0 }
    }
}
