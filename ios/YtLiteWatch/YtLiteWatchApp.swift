import SwiftUI

/// The Apple Watch companion: Now Playing on the iPhone (play/pause, skip), and recent and
/// downloaded videos to start there. Everything runs on the phone, over WatchConnectivity.
@main
struct YtLiteWatchApp: App {
    @State private var link = PhoneLink.shared

    init() {
        PhoneLink.shared.activate()
    }

    var body: some Scene {
        WindowGroup {
            TabView {
                NowPlayingPage()
                LibraryPage()
            }
            .tabViewStyle(.verticalPage)
            .environment(link)
            .tint(.red)
            .alert(
                "Couldn't do that",
                isPresented: Binding(get: { link.problem != nil }, set: { if !$0 { link.problem = nil } })
            ) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(link.problem ?? "")
            }
        }
    }
}

/// What's playing on the phone, with its controls.
struct NowPlayingPage: View {
    @Environment(PhoneLink.self) private var link

    var body: some View {
        NavigationStack {
            Group {
                if let now = link.state.nowPlaying {
                    playing(now)
                } else {
                    ContentUnavailableView {
                        Label("Nothing playing", systemImage: "play.slash")
                    } description: {
                        Text(link.reachable
                            ? "Play something on your iPhone, or scroll down to pick a video."
                            : "Open yt-lite on your iPhone.")
                    }
                }
            }
            .navigationTitle("yt-lite")
        }
    }

    private func playing(_ now: WatchLink.NowPlaying) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            AsyncImage(url: now.thumbnailURL) { image in
                image.resizable().aspectRatio(16 / 9, contentMode: .fill)
            } placeholder: {
                Rectangle().fill(.quaternary)
            }
            .aspectRatio(16 / 9, contentMode: .fit)
            .clipShape(RoundedRectangle(cornerRadius: 8))

            Text(now.title)
                .font(.headline)
                .lineLimit(2)
            Text(now.channel)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .lineLimit(1)

            TimelineView(.periodic(from: .now, by: 1)) { context in
                let elapsed = now.elapsed(at: context.date)
                VStack(spacing: 2) {
                    if !now.live && now.duration > 0 {
                        ProgressView(value: min(elapsed / now.duration, 1))
                            .tint(.red)
                    }
                    HStack {
                        Text(now.live ? "LIVE" : clock(elapsed))
                        Spacer()
                        if !now.live { Text(clock(now.duration)) }
                    }
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(.secondary)
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .bottomBar) {
                Button {
                    link.send(.skip(seconds: -15))
                } label: {
                    Image(systemName: "gobackward.15")
                }
                .accessibilityLabel("Back 15 seconds")
                Button {
                    link.send(.togglePlay)
                } label: {
                    Image(systemName: now.playing ? "pause.fill" : "play.fill")
                }
                .controlSize(.large)
                .accessibilityLabel(now.playing ? "Pause" : "Play")
                Button {
                    link.send(.skip(seconds: 30))
                } label: {
                    Image(systemName: "goforward.30")
                }
                .accessibilityLabel("Forward 30 seconds")
            }
        }
    }
}

/// Downloads and recent videos, to start on the phone.
struct LibraryPage: View {
    @Environment(PhoneLink.self) private var link

    var body: some View {
        NavigationStack {
            List {
                if let library = link.library {
                    if !library.downloads.isEmpty {
                        Section("Downloaded") {
                            ForEach(library.downloads) { ItemRow(item: $0) }
                        }
                    }
                    if !library.recent.isEmpty {
                        Section("Recent") {
                            ForEach(library.recent) { ItemRow(item: $0) }
                        }
                    }
                    if library.downloads.isEmpty && library.recent.isEmpty {
                        Text("Videos you watch or download on your iPhone show up here.")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                } else if link.loading {
                    ProgressView()
                } else {
                    Text(link.reachable ? "Loading…" : "Open yt-lite on your iPhone to see your videos.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            .navigationTitle("Videos")
            .refreshable { link.send(.refresh) }
        }
        .onAppear { if link.reachable { link.send(.refresh) } }
    }
}

private struct ItemRow: View {
    @Environment(PhoneLink.self) private var link
    let item: WatchLink.Item

    var body: some View {
        Button {
            // Listening is what a watch is for; the phone plays video if it's on screen
            // and Audio only is off.
            link.send(.play(id: item.id, audioOnly: nil))
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(item.title)
                    .font(.footnote.weight(.semibold))
                    .lineLimit(2)
                HStack(spacing: 4) {
                    if item.downloaded {
                        Image(systemName: "arrow.down.circle.fill").foregroundStyle(.red)
                    }
                    Text(item.channel).lineLimit(1)
                    if let secs = item.durationSecs, secs > 0 {
                        Text("· \(clock(Double(secs)))")
                    }
                }
                .font(.caption2)
                .foregroundStyle(.secondary)
                if let progress = item.progress {
                    ProgressView(value: progress).tint(.red)
                }
            }
        }
        .swipeActions {
            Button {
                link.send(.play(id: item.id, audioOnly: true))
            } label: {
                Label("Listen", systemImage: "headphones")
            }
            .tint(.red)
        }
    }
}

/// "12:58", "1:52:30".
func clock(_ secs: Double) -> String {
    guard secs.isFinite, secs > 0 else { return "0:00" }
    let s = Int(secs)
    return s >= 3600
        ? String(format: "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60)
        : String(format: "%d:%02d", s / 60, s % 60)
}
