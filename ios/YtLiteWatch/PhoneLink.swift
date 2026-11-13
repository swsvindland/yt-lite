import Foundation
import Observation
import WatchConnectivity

/// The watch's side of `WatchLink`: what's playing on the iPhone, and the buttons that
/// control it. The phone does everything (the watch app has no Rust core).
@Observable
@MainActor
final class PhoneLink: NSObject, WCSessionDelegate {
    static let shared = PhoneLink()

    private(set) var state = WatchLink.State(nowPlaying: nil)
    /// Last heard from the phone; kept for when it's out of reach.
    private(set) var library: WatchLink.Library? = PhoneLink.savedLibrary()
    private(set) var reachable = false
    private(set) var loading = false
    /// The phone couldn't do the last thing asked.
    var problem: String?

    func activate() {
        guard WCSession.isSupported() else { return }
        WCSession.default.delegate = self
        WCSession.default.activate()
    }

    func send(_ command: WatchLink.Command) {
        let session = WCSession.default
        guard session.activationState == .activated, session.isReachable else {
            problem = "Your iPhone isn't reachable."
            return
        }
        if case .refresh = command { loading = true }
        session.sendMessageData(WatchLink.encode(command)) { data in
            let reply = WatchLink.decode(WatchLink.Reply.self, from: data)
            Task { @MainActor in self.received(reply) }
        } errorHandler: { error in
            Task { @MainActor in
                self.loading = false
                self.problem = error.localizedDescription
            }
        }
    }

    private func received(_ reply: WatchLink.Reply?) {
        loading = false
        guard let reply else { return }
        state = reply.state
        if let library = reply.library {
            self.library = library
            UserDefaults.standard.set(WatchLink.encode(library), forKey: "library")
        }
        if let error = reply.error { problem = error }
    }

    private static func savedLibrary() -> WatchLink.Library? {
        UserDefaults.standard.data(forKey: "library").flatMap { WatchLink.decode(WatchLink.Library.self, from: $0) }
    }

    private func update(from session: WCSession) {
        reachable = session.isReachable
        if let data = session.receivedApplicationContext[WatchLink.contextKey] as? Data,
           let state = WatchLink.decode(WatchLink.State.self, from: data) {
            self.state = state
        }
    }

    // MARK: WCSessionDelegate

    nonisolated func session(_ session: WCSession, activationDidCompleteWith activationState: WCSessionActivationState, error: Error?) {
        Task { @MainActor in
            self.update(from: session)
            if session.isReachable { self.send(.refresh) }
        }
    }

    nonisolated func sessionReachabilityDidChange(_ session: WCSession) {
        Task { @MainActor in
            self.reachable = session.isReachable
            if session.isReachable { self.send(.refresh) }
        }
    }

    nonisolated func session(_ session: WCSession, didReceiveApplicationContext context: [String: Any]) {
        guard let data = context[WatchLink.contextKey] as? Data,
              let state = WatchLink.decode(WatchLink.State.self, from: data) else { return }
        Task { @MainActor in self.state = state }
    }

    nonisolated func session(_ session: WCSession, didReceiveMessageData data: Data) {
        guard let state = WatchLink.decode(WatchLink.State.self, from: data) else { return }
        Task { @MainActor in self.state = state }
    }
}
