import SwiftUI

/// One app for iPhone, iPad, Mac and Apple Vision Pro. iPhone: tabs. iPad, Mac and
/// Vision Pro: a sidebar (`SplitRootView`). Video plays in the system player: full screen
/// on iPhone and iPad, in a player window on the Mac, and in a watch window on Vision Pro.
@main
struct YtLiteApp: App {
    @State private var model = AppModel.shared

    init() {
        // Keep audio playing in the background and allow Picture in Picture.
        PlaybackSession.prepareAudio()
        DownloadManager.shared.setUp()
        #if os(iOS)
        WatchBridge.shared.activate()
        #endif
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .preferredColorScheme(.dark)
                .tint(.red)
        }
        #if os(macOS)
        .defaultSize(width: 1440, height: 900)
        .commands {
            SidebarCommands()
            InspectorCommands()
        }
        #endif

        #if os(macOS)
        // The player: one window, reused for every video.
        Window("Player", id: PlayerPresenter.windowID) {
            PlayerWindow()
                .environment(model)
                .preferredColorScheme(.dark)
                .tint(.red)
        }
        .defaultSize(width: 1280, height: 720)
        .windowToolbarStyle(.unifiedCompact)

        Settings {
            SettingsScreen()
                .environment(model)
                .frame(width: 520, height: 640)
                .preferredColorScheme(.dark)
                .tint(.red)
        }
        #elseif os(visionOS)
        // The watch page: the system player and the video's details, in its own window.
        WindowGroup(id: PlayerPresenter.windowID, for: String.self) { _ in
            PlayerWindow()
                .environment(model)
                // Open channel: on the main window's section.
                .environment(SplitNavigation.shared)
                .tint(.red)
        }
        .defaultSize(width: 760, height: 1040)
        #endif
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.scenePhase) private var scenePhase
    @State private var audio = AudioPlayer.shared
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #else
    @Environment(\.openWindow) private var openWindow
    #endif

    var body: some View {
        layout
            .alert(
                "Something went wrong",
                isPresented: Binding(get: { model.errorMessage != nil }, set: { if !$0 { model.errorMessage = nil } })
            ) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(model.errorMessage ?? "")
            }
            #if os(iOS)
            .sheet(item: Binding(get: { model.detailsVideo }, set: { model.detailsVideo = $0 })) { video in
                DetailsSheet(video: video)
            }
            #endif
            .overlay {
                if model.resolving { OpeningNotice() }
            }
            .sheet(isPresented: Binding(get: { audio.showsPlayer }, set: { audio.showsPlayer = $0 })) {
                AudioPlayerSheet()
            }
            #if os(iOS)
            .task {
                // Once the first list has settled.
                try? await Task.sleep(for: .seconds(1))
                PlayerPresenter.shared.warmUp()
            }
            #endif
            .onChange(of: scenePhase, initial: true) { _, phase in
                model.onScreen = phase != .background
                switch phase {
                case .active:
                    Task { await model.checkSignIn() }
                    DownloadManager.shared.resume()
                    CloudSync.shared.appBecameActive()
                case .background:
                    DownloadManager.shared.scheduleBackgroundWork()
                default:
                    break
                }
            }
            #if !os(iOS)
            .onAppear {
                PlayerPresenter.shared.openWindow = openWindow
                DownloadManager.shared.scheduleBackgroundWork()
            }
            #endif
    }

    @ViewBuilder private var layout: some View {
        #if os(iOS)
        // iPad at full or half width gets the sidebar; iPhone (even a big one in landscape)
        // and iPad in Slide Over keep the tabs.
        if sizeClass == .regular && UIDevice.current.userInterfaceIdiom == .pad {
            SplitRootView()
        } else {
            PhoneTabs()
        }
        #else
        SplitRootView()
        #endif
    }
}

/// Shown only if a video takes a while to open: most start in a fraction of a second, and a
/// notice that flashes by is worse than none.
private struct OpeningNotice: View {
    @State private var visible = false

    var body: some View {
        ProgressView("Opening…")
            .padding(20)
            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 14))
            .opacity(visible ? 1 : 0)
            .accessibilityHidden(!visible)
            .task {
                try? await Task.sleep(for: .milliseconds(400))
                guard !Task.isCancelled else { return }
                withAnimation(.easeOut(duration: 0.15)) { visible = true }
            }
    }
}

/// iPhone: a tab per section, the mini player above the tab bar.
struct PhoneTabs: View {
    #if os(iOS)
    @State private var audio = AudioPlayer.shared

    var body: some View {
        if #available(iOS 26.1, *) {
            // The system's place for one: it follows the tab bar.
            tabs.tabViewBottomAccessory(isEnabled: audio.current != nil) { MiniPlayer(inTabBar: true) }
        } else {
            tabs.safeAreaInset(edge: .bottom) {
                MiniPlayer().padding(.bottom, 52)
            }
        }
    }
    #else
    var body: some View { tabs }
    #endif

    private var tabs: some View {
        TabView {
            FeedScreen(feed: .subscriptions, title: "Subscriptions")
                .tabItem { Label("Subs", systemImage: "rectangle.stack") }
            FeedScreen(feed: .forYou, title: "For you")
                .tabItem { Label("For you", systemImage: "star") }
            ExploreScreen()
                .tabItem { Label("Explore", systemImage: "globe") }
            SearchScreen()
                .tabItem { Label("Search", systemImage: "magnifyingglass") }
            YouScreen()
                .tabItem { Label("You", systemImage: "person.crop.circle") }
        }
    }
}
