import Foundation

/// What the iPhone app and its Apple Watch app say to each other over WatchConnectivity,
/// as JSON. Compiled into both (the watch app has no Rust core: the phone does the work).
///
/// - Phone → watch: `State` (what's playing), as the application context (the latest one
///   reaches the watch whenever it next runs) and, while the watch app is open, as a
///   message too, so the buttons feel immediate.
/// - Watch → phone: a `Command` message; the phone replies with a `Reply`.
enum WatchLink {
    /// What's playing on the phone.
    struct NowPlaying: Codable, Equatable {
        var videoId: String
        var title: String
        var channel: String
        var playing: Bool
        /// Seconds, as of `at`: the watch runs the clock on from there while `playing`.
        var elapsed: Double
        var duration: Double
        var live: Bool
        var at: Date

        func elapsed(at date: Date) -> Double {
            guard playing else { return elapsed }
            let now = elapsed + date.timeIntervalSince(at)
            return duration > 0 ? min(now, duration) : now
        }
    }

    struct State: Codable, Equatable {
        var nowPlaying: NowPlaying?
    }

    /// A video the watch can start on the phone.
    struct Item: Codable, Identifiable, Hashable {
        var id: String
        var title: String
        var channel: String
        var durationSecs: UInt32?
        /// Fraction played, if stopped partway.
        var progress: Double?
        var downloaded: Bool
    }

    struct Library: Codable, Equatable {
        /// History, most recent first.
        var recent: [Item]
        var downloads: [Item]
    }

    enum Command: Codable {
        case togglePlay
        case skip(seconds: Double)
        case stop
        /// `audioOnly: nil`: the phone's setting (audio only anyway if the phone app isn't
        /// on screen, since it can't show video then).
        case play(id: String, audioOnly: Bool?)
        /// Just the reply.
        case refresh
    }

    struct Reply: Codable {
        var state: State
        /// With `refresh`.
        var library: Library?
        /// Couldn't do it ("Sign in on your iPhone", …).
        var error: String?
    }

    static func encode<T: Encodable>(_ value: T) -> Data {
        (try? JSONEncoder().encode(value)) ?? Data()
    }

    static func decode<T: Decodable>(_ type: T.Type, from data: Data) -> T? {
        try? JSONDecoder().decode(type, from: data)
    }

    /// The application context's one key.
    static let contextKey = "state"
}

extension WatchLink.Item {
    var thumbnailURL: URL? { URL(string: "https://i.ytimg.com/vi/\(id)/mqdefault.jpg") }
}

extension WatchLink.NowPlaying {
    var thumbnailURL: URL? { URL(string: "https://i.ytimg.com/vi/\(videoId)/mqdefault.jpg") }
}
