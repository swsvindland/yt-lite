#if os(macOS) || os(visionOS)
import AVKit
import SwiftUI

/// Plays video in a window of its own (iPhone and iPad present it full screen instead;
/// see PlayerView.swift). On the Mac: the system player (`AVPlayerView`: full screen,
/// Picture in Picture, AirPlay) filling a player window. On Vision Pro: the watch page,
/// with the system player on top and the video's details and Up next below. Closing the
/// window stops playback.
@Observable
@MainActor
final class PlayerPresenter {
    static let shared = PlayerPresenter()
    static let windowID = "player"

    private(set) var item: PlayItem?
    private(set) var player: AVPlayer?
    /// From the main window (`RootView`): opens the player window.
    @ObservationIgnored var openWindow: OpenWindowAction?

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
        self.item = item
        self.player = player
        follow(player, item, backgroundPlayback: backgroundPlayback)
        #if os(macOS)
        openWindow?(id: Self.windowID)
        #else
        // One watch window, reused: the same value brings the open one forward.
        openWindow?(id: Self.windowID, value: Self.windowID)
        #endif
        player.play()
    }

    private func makePlayer(_ item: PlayItem, url: URL, backgroundPlayback: Bool) -> AVPlayer {
        let playerItem = AVPlayerItem(url: url)
        // Cap the HLS variant; width allows up to 2:1 frames.
        playerItem.preferredMaximumResolution = CGSize(width: item.maxHeight * 2, height: item.maxHeight)
        let player = AVPlayer(playerItem: playerItem)
        #if os(visionOS)
        player.audiovisualBackgroundPlaybackPolicy = backgroundPlayback ? .continuesIfPossible : .pauses
        #endif
        return player
    }

    private func follow(_ player: AVPlayer, _ item: PlayItem, backgroundPlayback: Bool) {
        NowPlaying.shared.attach(player: player, video: item.video)
        PlaybackProgress.shared.attach(player: player, video: item.video)
        PlaybackSession.shared.attach(player: player, video: item.video, audioOnly: false) { [weak self] url, position in
            // The same video on a new player, in the same window.
            guard let self else { return }
            let player = makePlayer(item, url: url, backgroundPlayback: backgroundPlayback)
            if position > 0 { player.seek(to: CMTime(seconds: position, preferredTimescale: 600)) }
            self.player = player
            follow(player, item, backgroundPlayback: backgroundPlayback)
            player.play()
        }
    }

    /// Seeks if `videoID` is what's playing.
    func seekIfPlaying(videoID: String, to secs: Double) -> Bool {
        guard item?.id == videoID, let player else { return false }
        player.seek(to: CMTime(seconds: secs, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        return true
    }

    func stop() {
        guard let player else { return }
        PlaybackProgress.shared.detach(player)
        PlaybackSession.shared.detach(player)
        player.pause()
        NowPlaying.shared.detach()
        self.player = nil
        item = nil
    }
}

/// The player window's content.
struct PlayerWindow: View {
    @State private var presenter = PlayerPresenter.shared
    @Environment(\.dismissWindow) private var dismissWindow

    var body: some View {
        Group {
            if let player = presenter.player, let item = presenter.item {
                #if os(macOS)
                SystemPlayer(player: player)
                    .ignoresSafeArea()
                    .navigationTitle(item.video.title)
                    .navigationSubtitle(item.video.channel)
                #else
                WatchPage(player: player, video: item.video)
                #endif
            } else {
                // Restored at launch, or the video was switched to audio only.
                Color.clear.onAppear { dismissWindow() }
            }
        }
        #if os(macOS)
        .background(.black)
        #endif
        .onChange(of: presenter.player == nil) { _, stopped in
            if stopped { dismissWindow() }
        }
        .onDisappear { presenter.stop() }
    }
}

#if os(macOS)
/// AppKit's system player.
struct SystemPlayer: NSViewRepresentable {
    let player: AVPlayer

    func makeNSView(context: Context) -> AVPlayerView {
        let view = AVPlayerView()
        view.controlsStyle = .floating
        view.allowsPictureInPicturePlayback = true
        view.showsFullScreenToggleButton = true
        view.showsSharingServiceButton = false
        // NowPlaying publishes the title, channel and artwork.
        view.updatesNowPlayingInfoCenter = false
        view.player = player
        return view
    }

    func updateNSView(_ view: AVPlayerView, context: Context) {
        if view.player !== player { view.player = player }
    }
}
#else
/// UIKit's system player, inline at the top of the watch page (it docks into the
/// environment from its own controls).
struct SystemPlayer: UIViewControllerRepresentable {
    let player: AVPlayer

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let controller = AVPlayerViewController()
        controller.updatesNowPlayingInfoCenter = false
        controller.player = player
        return controller
    }

    func updateUIViewController(_ controller: AVPlayerViewController, context: Context) {
        if controller.player !== player { controller.player = player }
    }
}

/// Vision Pro's watch window (the design's Watch page): the player, then the video's
/// details and actions, then what comes after it in the list it was started from.
struct WatchPage: View {
    @Environment(AppModel.self) private var model
    let player: AVPlayer
    let video: Video
    @State private var current: Video?

    var body: some View {
        let video = current ?? video
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                SystemPlayer(player: player)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 24))
                VideoDetails(video: video, inPlayer: true)
                if !upNext.isEmpty {
                    VStack(alignment: .leading, spacing: 14) {
                        Text("Up next").font(.title3.weight(.semibold))
                        ForEach(upNext) { next in
                            Button {
                                model.play(next)
                            } label: {
                                UpNextRow(video: next)
                            }
                            .buttonStyle(.plain)
                            .hoverEffect()
                        }
                    }
                }
            }
            .padding(28)
        }
        .onChange(of: model.listsVersion) {
            Task { current = await model.videos(ids: [video.id])?.first }
        }
        .onChange(of: self.video.id) { current = nil }
    }

    /// The next few unwatched videos after this one in the list it was played from.
    private var upNext: [Video] {
        let list = model.playedFrom
        guard let index = list.firstIndex(where: { $0.id == video.id }) else {
            return Array(list.filter { !$0.watched }.prefix(5))
        }
        let after = list[(index + 1)...] + list[..<index]
        return Array(after.filter { !$0.watched && $0.id != video.id }.prefix(5))
    }
}

private struct UpNextRow: View {
    let video: Video

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Thumbnail(url: video.thumbnailURL, fallback: video.coverURL)
                .frame(width: 168, height: 94)
                .overlay(alignment: .bottomTrailing) {
                    if let duration = video.durationText {
                        Text(duration)
                            .font(.caption2.weight(.semibold))
                            .monospacedDigit()
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(.black.opacity(0.8), in: RoundedRectangle(cornerRadius: 4))
                            .foregroundStyle(.white)
                            .padding(6)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 4) {
                Text(video.title).font(.headline).lineLimit(2)
                Text(video.channel).font(.subheadline).foregroundStyle(.secondary)
                Text(video.ageText).font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }
}
#endif
#endif
