import SwiftUI

/// A channel's page, pushed on the current tab.
struct ChannelRoute: Hashable {
    let id: String
    let title: String
}

/// The channels you subscribe to (from Subscriptions).
struct SubscriptionsRoute: Hashable {}

/// Opens a channel's page on the current tab, from anywhere in it,
/// long-press menus included (`ChannelNavigation`).
struct OpenChannel {
    var action: (ChannelRoute) -> Void = { _ in }
    func callAsFunction(_ route: ChannelRoute) { action(route) }
}

extension EnvironmentValues {
    @Entry var openChannel = OpenChannel()
}

/// A tab's NavigationStack that channel pages can be pushed on.
struct ChannelNavigation<Content: View>: View {
    private let content: Content
    @State private var path = NavigationPath()
    /// The sidebar layout: its inspector and watch window open channels here too.
    @Environment(SplitNavigation.self) private var split: SplitNavigation?

    init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    var body: some View {
        NavigationStack(path: $path) {
            content
                .navigationDestination(for: ChannelRoute.self) { ChannelScreen(route: $0) }
                .navigationDestination(for: SubscriptionsRoute.self) { _ in SubscriptionsListScreen() }
        }
        .environment(\.openChannel, OpenChannel { path.append($0) })
        .onAppear { split?.openChannel = OpenChannel { path.append($0) } }
    }
}

/// A channel: who it is, how established, Subscribe, and its videos (newest
/// first, more as you scroll).
struct ChannelScreen: View {
    @Environment(AppModel.self) private var model
    let route: ChannelRoute

    @State private var channel: Channel?
    @State private var videos: [Video] = []
    @State private var continuation: String?
    @State private var loading = false
    @State private var loadingMore = false
    @State private var failure: String?

    var body: some View {
        ScrollView {
            if let channel {
                ChannelHeader(channel: channel) { subscribed in
                    self.channel?.subscribed = subscribed
                    model.setSubscribed(channel, subscribed)
                }
            }
            if videos.isEmpty {
                if let failure, !loading {
                    EmptyState(icon: "exclamationmark.triangle", title: "Couldn't load", message: failure) {
                        Task { await load() }
                    }
                } else if loading {
                    VideoGridPlaceholder().padding(.top, 8)
                } else if channel != nil {
                    EmptyState(icon: "tray", title: "No videos", message: "This channel has no videos yet, or only Shorts.")
                }
            } else {
                VideoGrid(videos: videos, channelId: route.id, onReachEnd: { Task { await loadMore() } })
                if loadingMore { ProgressView().padding() }
            }
        }
        .navigationTitle(channel?.title ?? route.title)
        .inlineNavigationTitle()
        .refreshable { await load() }
        .task { if channel == nil { await load() } }
        .reloadsWithLists {
            let latest = await model.latest(videos)
            let fresh = videos.updated(with: latest)
            if fresh != videos { videos = fresh }
        }
    }

    private func load() async {
        loading = true
        defer { loading = false }
        do {
            let page = try await model.channel(route.id)
            channel = page.channel
            videos = page.videos
            continuation = page.continuation
            failure = nil
        } catch {
            failure = describe(error)
        }
    }

    private func loadMore() async {
        guard let channel, let token = continuation, !loadingMore else { return }
        loadingMore = true
        defer { loadingMore = false }
        do {
            let more = try await model.channelVideos(channel, after: token)
            let known = Set(videos.map(\.id))
            videos += more.videos.filter { !known.contains($0.id) }
            continuation = more.continuation
        } catch {
            // Scrolling to the end again retries.
        }
    }
}

private struct ChannelHeader: View {
    let channel: Channel
    let setSubscribed: (Bool) -> Void
    @State private var expanded = false

    var body: some View {
        VStack(spacing: 12) {
            ChannelAvatar(url: channel.avatarURL, size: 84)
            VStack(spacing: 4) {
                Text(channel.title).font(.title2.weight(.bold)).multilineTextAlignment(.center)
                if let handle = channel.handle {
                    Text(handle).font(.subheadline).foregroundStyle(.secondary)
                }
                Text(channel.statsText).font(.footnote).foregroundStyle(.secondary)
            }
            if channel.subscribed {
                Button {
                    setSubscribed(false)
                } label: {
                    Label("Subscribed", systemImage: "checkmark")
                }
                .buttonStyle(.bordered)
                .tint(.secondary)
            } else {
                Button("Subscribe") { setSubscribed(true) }
                    .buttonStyle(.borderedProminent)
            }
            if channel.lowEffort {
                Label(channel.lowEffortExplanation, systemImage: "exclamationmark.triangle")
                    .font(.footnote)
                    .foregroundStyle(.orange)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 12))
            }
            if let description = channel.description {
                Text(description)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .lineLimit(expanded ? nil : 3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                    .onTapGesture { expanded.toggle() }
                    .accessibilityAddTraits(.isButton)
                    .accessibilityHint(expanded ? "Shows less" : "Shows all of it")
            }
        }
        .padding()
    }
}

/// A round channel picture (person symbol until it loads, or without one).
struct ChannelAvatar: View {
    let url: URL?
    var size: CGFloat = 48

    var body: some View {
        Thumbnail(url: url)
            .overlay {
                if url == nil {
                    Image(systemName: "person.fill").font(.system(size: size * 0.45)).foregroundStyle(.secondary)
                }
            }
            .frame(width: size, height: size)
            .clipShape(Circle())
    }
}

/// A channel in a list: picture, name, handle and subscribers, and whether
/// you subscribe or it looks mass-produced.
struct ChannelListRow: View {
    let channel: Channel

    var body: some View {
        HStack(spacing: 12) {
            ChannelAvatar(url: channel.avatarURL, size: 48)
            VStack(alignment: .leading, spacing: 2) {
                Text(channel.title).font(.headline).lineLimit(1)
                if !channel.detailText.isEmpty {
                    Text(channel.detailText).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
            if channel.lowEffort {
                Image(systemName: "exclamationmark.triangle")
                    .foregroundStyle(.orange)
                    .accessibilityLabel("Looks mass-produced")
            }
            if channel.subscribed {
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(.red)
                    .accessibilityLabel("Subscribed")
            }
        }
        .contentShape(Rectangle())
    }
}

/// The channels you subscribe to: open one, or swipe to unsubscribe.
struct SubscriptionsListScreen: View {
    @Environment(AppModel.self) private var model
    @State private var channels: [Channel] = []
    @State private var loaded = false

    var body: some View {
        List {
            Section {
                ForEach(channels, id: \.id) { channel in
                    NavigationLink(value: ChannelRoute(id: channel.id, title: channel.title)) {
                        ChannelListRow(channel: channel)
                    }
                    .swipeActions {
                        Button("Unsubscribe", role: .destructive) {
                            channels.removeAll { $0.id == channel.id }
                            model.setSubscribed(channel, false)
                        }
                    }
                }
            } footer: {
                if !channels.isEmpty {
                    Text(model.signedIn
                        ? "Your subscriptions are kept in yt-lite. Channels you subscribe to on YouTube are added when Subscriptions refreshes; subscribing or unsubscribing here doesn't change your YouTube account."
                        : "Your subscriptions are kept in yt-lite, no account needed. Sign in to also bring over the channels you subscribe to on YouTube.")
                }
            }
        }
        .overlay {
            if loaded && channels.isEmpty {
                EmptyState(
                    icon: "person.2",
                    title: "No subscriptions",
                    message: "Find channels in Search, or \(ThisDevice.openMenu.lowercased()) and go to its channel, then subscribe."
                )
            }
        }
        .navigationTitle("Channels")
        .task { await reload() }
        .onChange(of: model.subscriptionsVersion) { Task { await reload() } }
    }

    private func reload() async {
        if let fresh = try? await model.subscriptions() { channels = fresh }
        loaded = true
    }
}

extension Channel {
    var avatarURL: URL? { avatarUrl.flatMap(URL.init(string:)) }

    /// "8.7M subscribers · 247 videos · Joined Mar 2015".
    var statsText: String {
        var parts: [String] = []
        if let subscribers {
            parts.append("\(CountText.compact(subscribers)) subscriber\(subscribers == 1 ? "" : "s")")
        }
        if let videoCount {
            parts.append("\(videoCount.formatted()) video\(videoCount == 1 ? "" : "s")")
        }
        if let joined = joinedDate {
            parts.append("Joined \(joined.formatted(.dateTime.month(.abbreviated).year()))")
        }
        return parts.joined(separator: " · ")
    }

    /// "@handle · 8.7M subscribers" (lists).
    var detailText: String {
        [handle, subscribers.map { "\(CountText.compact($0)) subscribers" }]
            .compactMap { $0 }
            .joined(separator: " · ")
    }

    var joinedDate: Date? { joined.map { Date(timeIntervalSince1970: TimeInterval($0)) } }

    /// Why it's flagged, in numbers.
    var lowEffortExplanation: String {
        var why = "This channel looks mass-produced"
        if let joined = joinedDate, let videoCount {
            let weeks = max(Date.now.timeIntervalSince(joined) / 604_800, 4)
            let perWeek = Int((Double(videoCount) / weeks).rounded())
            why += ": it started \(joined.formatted(.relative(presentation: .named))) and already has \(videoCount.formatted()) videos, about \(perWeek) a week"
        }
        return why + ". yt-lite leaves channels like this out of For you, Explore and Search (Settings)."
    }
}
