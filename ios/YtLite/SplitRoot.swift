import SwiftUI

/// The sidebar's sections (iPad, Mac, Vision Pro). The phone's You tab is split into
/// History, Downloads and Settings here, and its Channels button gets its own row.
enum SidebarSection: String, Hashable, CaseIterable, Identifiable {
    case subscriptions, forYou, explore, search, history, downloads, channels, settings

    var id: Self { self }

    static let feeds: [Self] = [.subscriptions, .forYou, .explore, .search]
    static let library: [Self] = [.history, .downloads, .channels]

    var title: String {
        switch self {
        case .subscriptions: "Subscriptions"
        case .forYou: "For you"
        case .explore: "Explore"
        case .search: "Search"
        case .history: "History"
        case .downloads: "Downloads"
        case .channels: "Channels"
        case .settings: "Settings"
        }
    }

    var icon: String {
        switch self {
        case .subscriptions: "rectangle.stack"
        case .forYou: "star"
        case .explore: "safari"
        case .search: "magnifyingglass"
        case .history: "clock"
        case .downloads: "arrow.down.circle"
        case .channels: "person.2"
        case .settings: "slider.horizontal.3"
        }
    }
}

/// What the split layout's columns and windows share. On the Mac a click selects a video
/// (a ring around it, its details in the inspector) and a double click plays it; elsewhere
/// a tap plays it, as on the phone.
@Observable
@MainActor
final class SplitNavigation {
    static let shared = SplitNavigation()

    var selected: Video?
    /// The Mac: click to select, double-click to play.
    let selectsOnClick: Bool
    /// Opens a channel on the section showing (the inspector and the watch window are
    /// outside its navigation stack). Set by `ChannelNavigation`.
    @ObservationIgnored var openChannel: OpenChannel?

    private init() {
        #if os(macOS)
        selectsOnClick = true
        #else
        selectsOnClick = false
        #endif
    }
}

/// iPad (regular width), Mac and Vision Pro: sidebar, then the section's grid; on the Mac,
/// the selected video's details in an inspector on the right (the design's Desktop window).
struct SplitRootView: View {
    @SceneStorage("section") private var section: SidebarSection = .subscriptions
    @State private var navigation = SplitNavigation.shared
    #if os(macOS)
    @SceneStorage("inspector") private var showInspector = true
    #endif

    var body: some View {
        NavigationSplitView {
            List(selection: Binding<SidebarSection?>(get: { section }, set: { if let new = $0 { section = new } })) {
                Section {
                    ForEach(SidebarSection.feeds) { row($0) }
                }
                Section("Library") {
                    ForEach(SidebarSection.library) { row($0) }
                }
                row(.settings)
            }
            .navigationTitle("yt-lite")
            #if os(macOS)
            .navigationSplitViewColumnWidth(min: 180, ideal: 210, max: 280)
            #endif
        } detail: {
            detail
                .safeAreaInset(edge: .bottom) { MiniPlayer() }
                #if os(macOS)
                .inspector(isPresented: $showInspector) {
                    VideoInspector()
                        .inspectorColumnWidth(min: 300, ideal: 340, max: 440)
                }
                .toolbar {
                    ToolbarItem(placement: .primaryAction) {
                        Button {
                            showInspector.toggle()
                        } label: {
                            Label("Details", systemImage: "sidebar.right")
                        }
                        .help("Show or hide the selected video's details")
                    }
                }
                #endif
        }
        .environment(navigation)
        #if DEBUG
        // Screenshots: `-ScreenshotSection explore` opens a section at launch.
        .onAppear {
            if let name = UserDefaults.standard.string(forKey: "ScreenshotSection"),
               let start = SidebarSection(rawValue: name) {
                section = start
            }
        }
        #endif
    }

    private func row(_ item: SidebarSection) -> some View {
        NavigationLink(value: item) {
            Label(item.title, systemImage: item.icon)
        }
    }

    @ViewBuilder private var detail: some View {
        switch section {
        case .subscriptions: FeedScreen(feed: .subscriptions, title: "Subscriptions")
        case .forYou: FeedScreen(feed: .forYou, title: "For you")
        case .explore: ExploreScreen()
        case .search: SearchScreen()
        case .history: HistoryScreen()
        case .downloads: ChannelNavigation { DownloadsScreen() }
        case .channels: ChannelNavigation { SubscriptionsListScreen() }
        case .settings: NavigationStack { SettingsScreen() }
        }
    }
}

/// History on its own (the phone shows it under You).
struct HistoryScreen: View {
    @Environment(AppModel.self) private var model
    @State private var videos: [Video] = []
    @State private var loaded = false
    @State private var confirmClear = false

    var body: some View {
        ChannelNavigation {
            ScrollView {
                if videos.isEmpty {
                    if loaded {
                        EmptyState(
                            icon: "clock.arrow.circlepath",
                            title: "No history yet",
                            message: "Videos you play or mark as watched show up here, most recent first."
                        )
                    }
                } else {
                    VideoGrid(videos: videos, inHistory: true).padding(.top, 8)
                }
            }
            .navigationTitle("History")
            .toolbar {
                if !videos.isEmpty {
                    ToolbarItem(placement: .trailingBar) {
                        Button("Clear", role: .destructive) { confirmClear = true }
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
