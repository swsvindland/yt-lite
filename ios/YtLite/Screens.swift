import SwiftUI

/// Subscriptions or For you: cached list first, then a refresh.
struct FeedScreen: View {
    @Environment(AppModel.self) private var model
    let feed: Feed
    let title: String

    @State private var videos: [Video] = []
    @State private var loading = false
    @State private var failure: String?
    @State private var lastRefresh: Date?
    /// Subscribed to a channel since the last refresh: fetch its uploads
    /// when this tab shows again.
    @State private var needsRefresh = false
    /// The sidebar layout (iPad, Mac, Vision Pro) has the design's All / Unwatched / In
    /// progress chips; the phone doesn't.
    @Environment(SplitNavigation.self) private var split: SplitNavigation?
    @State private var filter = FeedFilter.all

    var body: some View {
        ChannelNavigation {
            ScrollView {
                if split != nil && !videos.isEmpty {
                    FeedFilterChips(filter: $filter)
                }
                if videos.isEmpty {
                    emptyState
                } else {
                    VideoGrid(videos: filter.apply(videos)).padding(.top, 8)
                }
            }
            .navigationTitle(title)
            .refreshable { await refresh() }
            .overlay(alignment: .top) {
                if loading && videos.isEmpty { ProgressView().padding(.top, 120) }
            }
            .toolbar {
                if feed == .subscriptions {
                    ToolbarItem(placement: .trailingBar) {
                        NavigationLink(value: SubscriptionsRoute()) {
                            Label("Channels", systemImage: "person.2")
                        }
                    }
                }
                #if os(macOS)
                // No pull to refresh on the Mac.
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        Task { await refresh() }
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .keyboardShortcut("r")
                    .disabled(loading)
                }
                #endif
            }
        }
        .task {
            await reload()
            if lastRefresh.map({ Date.now.timeIntervalSince($0) > 15 * 60 }) ?? true {
                await refresh()
            }
        }
        .onAppear {
            if needsRefresh { Task { await refresh() } }
        }
        .onChange(of: model.listsVersion) { Task { await reload() } }
        .onChange(of: model.subscriptionsVersion) {
            guard feed == .subscriptions else { return }
            needsRefresh = true
            Task { await reload() }
        }
        .onChange(of: model.signedIn) { _, signedIn in
            if signedIn && feed == .subscriptions { Task { await refresh() } }
        }
    }

    @ViewBuilder private var emptyState: some View {
        if let failure {
            EmptyState(icon: "exclamationmark.triangle", title: "Couldn't load", message: failure)
        } else if loading {
            EmptyView()
        } else if feed == .subscriptions && !model.signedIn {
            VStack(spacing: 16) {
                EmptyState(
                    icon: "person.crop.circle",
                    title: "No subscriptions yet",
                    message: "Sign in to bring over the channels you subscribe to on YouTube, or find channels in Search and subscribe right here."
                )
                if model.hasGoogleClient {
                    Button {
                        model.signIn()
                    } label: {
                        Label("Sign in with Google", systemImage: "person.crop.circle")
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(model.signingIn)
                }
            }
        } else if feed == .forYou {
            EmptyState(icon: "star", title: "Nothing here yet", message: "Watch a few videos and yt-lite will recommend more like them.")
        } else {
            EmptyState(icon: "tray", title: "No videos yet", message: "Pull down to refresh.")
        }
    }

    private func reload() async {
        if let fresh = try? await model.videos(feed) { videos = fresh }
    }

    private func refresh() async {
        loading = true
        needsRefresh = false
        defer { loading = false }
        do {
            try await model.refresh(feed)
            failure = nil
            lastRefresh = .now
        } catch FfiError.NotSignedIn {
            failure = nil
        } catch {
            failure = describe(error)
        }
        await reload()
    }
}

/// Which of a feed's videos the sidebar layout shows.
enum FeedFilter: String, CaseIterable {
    case all = "All"
    case unwatched = "Unwatched"
    case inProgress = "In progress"

    func apply(_ videos: [Video]) -> [Video] {
        switch self {
        case .all: videos
        case .unwatched: videos.filter { !$0.watched }
        case .inProgress: videos.filter { !$0.watched && $0.progress != nil }
        }
    }
}

/// The design's filter chips above the grid.
struct FeedFilterChips: View {
    @Binding var filter: FeedFilter

    var body: some View {
        HStack(spacing: 8) {
            ForEach(FeedFilter.allCases, id: \.self) { option in
                if option == filter {
                    Button(option.rawValue) {}
                        .buttonStyle(.borderedProminent)
                        .foregroundStyle(.background)
                } else {
                    Button(option.rawValue) { filter = option }
                        .buttonStyle(.bordered)
                }
            }
            Spacer()
        }
        .buttonBorderShape(.capsule)
        .tint(.neutralChip)
        .padding(.horizontal)
        .padding(.top, 8)
    }
}

/// Popular this week, by topic.
struct ExploreScreen: View {
    @Environment(AppModel.self) private var model
    @State private var topic = 0
    @State private var videos: [Video] = []
    @State private var loading = false
    @State private var failure: String?

    var body: some View {
        ChannelNavigation {
            ScrollView {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(Array(model.exploreTopics.enumerated()), id: \.offset) { index, name in
                            Button(name) {
                                topic = index
                                Task { await load() }
                            }
                            .buttonStyle(.bordered)
                            .tint(index == topic ? .red : .unselectedChip)
                        }
                    }
                    .padding(.horizontal)
                }
                .padding(.vertical, 8)
                if loading && videos.isEmpty {
                    ProgressView().padding(.top, 80)
                } else if let failure, videos.isEmpty {
                    EmptyState(icon: "exclamationmark.triangle", title: "Couldn't load", message: failure)
                } else {
                    VideoGrid(videos: videos)
                }
            }
            .navigationTitle("Explore")
            .refreshable { await load() }
            #if os(macOS)
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        Task { await load() }
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .keyboardShortcut("r")
                    .disabled(loading)
                }
            }
            #endif
        }
        .task { if videos.isEmpty { await load() } }
        .onChange(of: model.listsVersion) {
            Task { videos = await model.refreshed(videos, from: .explore) }
        }
    }

    private func load() async {
        loading = true
        defer { loading = false }
        do {
            videos = try await model.explore(topic: topic)
            failure = nil
        } catch {
            failure = describe(error)
        }
    }
}

/// Videos or channels.
struct SearchScreen: View {
    enum Scope: String, CaseIterable {
        case videos = "Videos"
        case channels = "Channels"
    }

    @Environment(AppModel.self) private var model
    @State private var query = ""
    @State private var scope = Scope.videos
    @State private var videos: [Video] = []
    @State private var channels: [Channel] = []
    @State private var loading = false
    @State private var failure: String?
    /// The query each scope's results are for.
    @State private var searched: [Scope: String] = [:]

    var body: some View {
        ChannelNavigation {
            ScrollView {
                Picker("Search for", selection: $scope) {
                    ForEach(Scope.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                .padding(.horizontal)
                .padding(.top, 8)
                if loading {
                    ProgressView().padding(.top, 80)
                } else if let failure {
                    EmptyState(icon: "exclamationmark.triangle", title: "Search failed", message: failure)
                } else if scope == .videos {
                    if videos.isEmpty {
                        EmptyState(
                            icon: "magnifyingglass",
                            title: searched[.videos] != nil ? "No results" : "Search YouTube",
                            message: "Results never include Shorts."
                        )
                    } else {
                        VideoGrid(videos: videos).padding(.top, 8)
                    }
                } else if channels.isEmpty {
                    EmptyState(
                        icon: "person.2",
                        title: searched[.channels] != nil ? "No channels found" : "Find channels",
                        message: "Open a channel to see its videos and subscribe."
                    )
                } else {
                    LazyVStack(spacing: 14) {
                        ForEach(channels, id: \.id) { channel in
                            NavigationLink(value: ChannelRoute(id: channel.id, title: channel.title)) {
                                ChannelListRow(channel: channel)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding()
                }
            }
            .navigationTitle("Search")
            .searchable(text: $query, placement: .screen, prompt: "Search YouTube")
            .onSubmit(of: .search) { Task { await run() } }
        }
        .onChange(of: scope) {
            failure = nil
            if !query.isEmpty && searched[scope] != query.trimmingCharacters(in: .whitespaces) {
                Task { await run() }
            }
        }
        .onChange(of: model.listsVersion) {
            Task { videos = await model.refreshed(videos, from: .search) }
        }
        .onChange(of: model.subscriptionsVersion) {
            // Subscribed from a channel's page: update the checkmarks.
            guard scope == .channels, let q = searched[.channels] else { return }
            Task { if let fresh = try? await model.searchChannels(q) { channels = fresh } }
        }
    }

    private func run() async {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return }
        loading = true
        defer { loading = false }
        do {
            switch scope {
            case .videos: videos = try await model.search(q)
            case .channels: channels = try await model.searchChannels(q)
            }
            failure = nil
        } catch {
            failure = describe(error)
        }
        searched[scope] = q
    }
}

/// Pushed from You (the gear).
struct SettingsScreen: View {
    @Environment(AppModel.self) private var model
    @State private var downloads = DownloadManager.shared

    var body: some View {
        @Bindable var model = model
        Form {
            Section {
                if model.signedIn {
                    Label("Signed in", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                    Button("Sign out", role: .destructive) { model.signOut() }
                } else if model.hasGoogleClient {
                    Button {
                        model.signIn()
                    } label: {
                        Label(model.signingIn ? "Waiting for Google…" : "Sign in with Google", systemImage: "person.crop.circle")
                    }
                    .disabled(model.signingIn)
                } else {
                    Text("No Google OAuth client was bundled. Run scripts/build-apple.sh on a Mac whose config.toml has one.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            } header: {
                Text("YouTube account")
            } footer: {
                if let problem = model.credentialProblem {
                    Label("Keychain unavailable: \(problem)", systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.orange)
                }
            }
            CloudSyncSection()
            Section {
                Picker("Maximum quality", selection: $model.maxHeight) {
                    Text("720p").tag(720)
                    Text("1080p").tag(1080)
                    Text("1440p").tag(1440)
                    Text("4K").tag(2160)
                }
                #if !os(macOS)
                Toggle("Keep playing in background", isOn: $model.backgroundPlayback)
                #endif
                Toggle("Audio only", isOn: $model.audioOnly)
            } header: {
                Text("Playback")
            } footer: {
                #if os(macOS)
                Text("Audio only: plays just the sound (great for podcasts), using far less data and battery. Right-click any video to choose per video.")
                #elseif os(visionOS)
                Text("Audio only: plays just the sound (great for podcasts). Long-press any video to choose per video.")
                #else
                Text("Background: videos keep playing as audio when you lock the phone or switch apps, with controls on the Lock Screen. Audio only: plays just the sound (great for podcasts), using far less data and battery. Long-press any video to choose per video.")
                #endif
            }
            Section {
                Toggle("Hide watched videos", isOn: $model.hideWatched)
                Toggle("Hide mass-produced channels", isOn: $model.hideLowEffort)
            } header: {
                Text("Feeds")
            } footer: {
                Text("For you, Explore and Search leave out channels under two years old that already average two or more uploads a week, which is what AI-generated channels tend to look like. For you also favors older channels with more subscribers. Subscriptions always show everything.")
            }
            Section {
                Picker("Download quality", selection: $downloads.quality) {
                    Text("360p").tag(360)
                    Text("480p").tag(480)
                    Text("720p").tag(720)
                    Text("1080p").tag(1080)
                }
                Toggle("Smart downloads", isOn: $downloads.smartEnabled)
                if downloads.smartEnabled {
                    Picker("Storage for smart downloads", selection: $downloads.smartGigabytes) {
                        ForEach([1, 2, 5, 10, 20], id: \.self) { Text("\($0) GB").tag($0) }
                    }
                    Button("Update smart downloads now") {
                        Task { await downloads.updateSmartNow() }
                    }
                    .disabled(downloads.running)
                }
            } header: {
                Text("Downloads")
            } footer: {
                Text("Smart downloads keep your newest subscription videos, then For you, ready to watch offline. They download while your \(ThisDevice.name) charges on Wi-Fi (usually overnight) and replace videos once you've watched them. With Audio only on, they save just the sound.")
            }
            Section {
                LabeledContent("Shorts", value: "Never shown")
                LabeledContent("Ads", value: "None")
            } footer: {
                Text("yt-lite resolves streams natively and plays them with the system player.")
            }
        }
        .navigationTitle("Settings")
        #if os(macOS)
        .formStyle(.grouped)
        #endif
    }
}

/// You: History (videos played or marked watched, most recent first), and
/// the way to Settings.
struct YouScreen: View {
    @Environment(AppModel.self) private var model
    @State private var videos: [Video] = []
    @State private var loaded = false
    @State private var confirmClear = false

    var body: some View {
        ChannelNavigation {
            ScrollView {
                NavigationLink {
                    DownloadsScreen()
                } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "arrow.down.circle").font(.title3).foregroundStyle(.red)
                        Text("Downloads").font(.headline)
                        Spacer()
                        Image(systemName: "chevron.right").foregroundStyle(.tertiary)
                    }
                    .padding(14)
                    .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 12))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.horizontal)
                .padding(.top, 8)
                HStack {
                    Text("History").font(.title2.weight(.bold))
                    Spacer()
                    if !videos.isEmpty {
                        Button("Clear", role: .destructive) { confirmClear = true }
                    }
                }
                .padding(.horizontal)
                .padding(.top, 8)
                if videos.isEmpty {
                    if loaded {
                        EmptyState(
                            icon: "clock.arrow.circlepath",
                            title: "No history yet",
                            message: "Videos you play or mark as watched show up here, most recent first."
                        )
                    }
                } else {
                    VideoGrid(videos: videos, inHistory: true).padding(.top, 4)
                }
            }
            .navigationTitle("You")
            .toolbar {
                ToolbarItem(placement: .trailingBar) {
                    NavigationLink {
                        SettingsScreen()
                    } label: {
                        Label("Settings", systemImage: "gearshape")
                    }
                }
            }
            .confirmationDialog("Clear watch history?", isPresented: $confirmClear, titleVisibility: .visible) {
                Button("Clear history", role: .destructive) { model.clearHistory() }
            } message: {
                Text("Every video leaves History, along with its resume point and watched mark. For you starts over too.")
            }
            .refreshable { await reload() }
        }
        .task { await reload() }
        .onChange(of: model.listsVersion) { Task { await reload() } }
    }

    private func reload() async {
        if let fresh = try? await model.history() { videos = fresh }
        loaded = true
    }
}
