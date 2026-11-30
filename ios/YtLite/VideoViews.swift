import SwiftUI

/// Adaptive grid of video cards: one column on iPhone, more on iPad and the Mac.
/// Tap to play; on the Mac, click to select and double-click to play (`SplitNavigation`).
/// `inHistory`: cards say when they were watched and can be removed.
/// `channelId`: the grid is that channel's page. `onReachEnd`: the last card
/// came on screen (load more).
struct VideoGrid: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openChannel) private var openChannel
    @Environment(SplitNavigation.self) private var split: SplitNavigation?
    let videos: [Video]
    var inHistory = false
    var channelId: String?
    var onReachEnd: (() -> Void)?

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: Self.minimumWidth), spacing: 16)], spacing: 20) {
            ForEach(videos) { video in
                VideoCard(
                    video: video, inHistory: inHistory,
                    selected: split?.selectsOnClick == true && split?.selected?.id == video.id
                )
                    .modifier(PlayOnTap(video: video, list: videos))
                    .onAppear { if video.id == videos.last?.id { onReachEnd?() } }
                    .contextMenu {
                        Button {
                            model.play(video, audioOnly: false, from: videos)
                        } label: {
                            Label("Watch", systemImage: "play.rectangle")
                        }
                        Button {
                            model.play(video, audioOnly: true, from: videos)
                        } label: {
                            Label("Listen (audio only)", systemImage: "headphones")
                        }
                        if video.progress != nil {
                            Button {
                                model.play(video, fromStart: true)
                            } label: {
                                Label("Start over", systemImage: "arrow.counterclockwise")
                            }
                        }
                        Button {
                            model.setWatched(video, !video.watched)
                        } label: {
                            Label(
                                video.watched ? "Mark as unwatched" : "Mark as watched",
                                systemImage: video.watched ? "eye.slash" : "eye"
                            )
                        }
                        DownloadActions(video: video)
                        if !video.channelId.isEmpty && video.channelId != channelId {
                            Button {
                                openChannel(ChannelRoute(id: video.channelId, title: video.channel))
                            } label: {
                                Label("Go to \(video.channel)", systemImage: "person.crop.square")
                            }
                        }
                        #if os(iOS)
                        Button {
                            model.detailsVideo = video
                        } label: {
                            Label("Details", systemImage: "info.circle")
                        }
                        #endif
                        ShareLink(item: video.watchURL)
                        if inHistory {
                            Button(role: .destructive) {
                                model.removeFromHistory(video)
                            } label: {
                                Label("Remove from history", systemImage: "minus.circle")
                            }
                        }
                    }
            }
        }
        .padding(.horizontal)
    }

    /// The design's desktop grid packs cards from 230 pt.
    private static var minimumWidth: CGFloat {
        #if os(macOS)
        230
        #else
        300
        #endif
    }
}

/// Tap plays, from this list (Vision Pro's watch window shows what comes after it). On
/// the Mac a click selects (at once) and a double click plays.
private struct PlayOnTap: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(SplitNavigation.self) private var split: SplitNavigation?
    let video: Video
    let list: [Video]

    func body(content: Content) -> some View {
        if let split, split.selectsOnClick {
            content
                .onTapGesture(count: 2) { model.play(video, from: list) }
                .simultaneousGesture(TapGesture().onEnded { split.selected = video })
        } else {
            content.onTapGesture { model.play(video, from: list) }
        }
    }
}

struct VideoCard: View {
    let video: Video
    var inHistory = false
    /// The Mac's selection: a ring around the thumbnail.
    var selected = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ZStack(alignment: .bottomTrailing) {
                Thumbnail(url: video.thumbnailURL)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 12))
                    .overlay {
                        if selected {
                            RoundedRectangle(cornerRadius: 15)
                                .strokeBorder(.primary, lineWidth: 2)
                                .padding(-5)
                        }
                    }

                if let duration = video.durationText {
                    Text(duration)
                        .font(.caption2.weight(.semibold))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(video.live ? Color.red : Color.black.opacity(0.78), in: RoundedRectangle(cornerRadius: 5))
                        .foregroundStyle(.white)
                        .padding(8)
                }
                if let fraction = video.progress ?? (video.watched ? 1 : nil) {
                    ProgressBar(fraction: fraction)
                }
            }
            .overlay(alignment: .topLeading) {
                if let badge = video.offlineBadge {
                    Image(systemName: badge)
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(5)
                        .background(.black.opacity(0.7), in: Circle())
                        .padding(8)
                        .accessibilityLabel(video.offline == .queued ? "Downloading" : "Downloaded")
                }
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(video.title)
                    .font(.subheadline.weight(.semibold))
                    .lineLimit(2)
                Text("\(video.channel) · \((inHistory ? video.watchedText : nil) ?? video.ageText)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .opacity(video.watched ? 0.55 : 1)
        .contentShape(Rectangle())
    }
}

/// A video thumbnail. Unlike AsyncImage, scrolling back doesn't download and
/// decode it again (`ThumbnailCache`), and a card that scrolls away lets go of
/// its image, so a long list doesn't keep hundreds of them in memory.
struct Thumbnail: View {
    let url: URL?
    @State private var loaded: PlatformImage?

    var body: some View {
        Rectangle()
            .fill(.quaternary)
            .overlay {
                if let image = loaded ?? ThumbnailCache.shared.cached(url) {
                    Image(platformImage: image).resizable().aspectRatio(contentMode: .fill)
                }
            }
            .clipped()
            .task(id: url) { loaded = await ThumbnailCache.shared.image(for: url) }
            .onDisappear { loaded = nil }
    }
}

/// Decoded thumbnails, a few screens' worth (NSCache also gives them up under
/// memory pressure), over a disk cache of the JPEGs. Emptied when the app goes
/// to the background, where playback can run for hours.
final class ThumbnailCache: @unchecked Sendable {
    static let shared = ThumbnailCache()

    /// Thread-safe.
    private let images = NSCache<NSURL, PlatformImage>()
    private let session: URLSession

    private init() {
        // mqdefault decodes to 320×180 (230 KB): about 100 of them.
        images.totalCostLimit = 24 << 20
        let config = URLSessionConfiguration.default
        let directory = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("thumbnails", isDirectory: true)
        // ~10 KB each. Decoded images are the memory cache.
        config.urlCache = URLCache(memoryCapacity: 0, diskCapacity: 100 << 20, directory: directory)
        session = URLSession(configuration: config)
        #if canImport(UIKit)
        NotificationCenter.default.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil
        ) { [images] _ in
            images.removeAllObjects()
        }
        #endif
    }

    func cached(_ url: URL?) -> PlatformImage? {
        url.flatMap { images.object(forKey: $0 as NSURL) }
    }

    /// Decoded off the main thread, ready to draw.
    func image(for url: URL?) async -> PlatformImage? {
        guard let url else { return nil }
        if let hit = cached(url) { return hit }
        var data = try? await session.data(from: url).0
        if data == nil {
            // Offline, a thumbnail seen before still shows (Downloads).
            let offline = URLRequest(url: url, cachePolicy: .returnCacheDataDontLoad)
            data = try? await session.data(for: offline).0
        }
        guard let data, let image = await PlatformImage.decoded(data) else { return nil }
        let cost = image.decodedCost ?? data.count
        images.setObject(image, forKey: url as NSURL, cost: cost)
        return image
    }
}

/// How much of a video was played, along the bottom of its thumbnail.
struct ProgressBar: View {
    let fraction: Double
    /// The thumbnail's.
    var cornerRadius: CGFloat = 12

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .leading) {
                Rectangle().fill(.white.opacity(0.3))
                Rectangle().fill(Color.red).frame(width: geometry.size.width * min(max(fraction, 0), 1))
            }
        }
        .frame(height: 4)
        .clipShape(UnevenRoundedRectangle(bottomLeadingRadius: cornerRadius, bottomTrailingRadius: cornerRadius))
    }
}

/// Centered icon + text for empty and error states.
struct EmptyState: View {
    let icon: String
    let title: String
    let message: String

    var body: some View {
        ContentUnavailableView {
            Label(title, systemImage: icon)
        } description: {
            Text(message)
        }
        .padding(.top, 80)
    }
}

/// Download, cancel, keep or remove, depending on what's downloaded.
struct DownloadActions: View {
    let video: Video

    var body: some View {
        let downloads = DownloadManager.shared
        switch video.offline {
        case .no:
            Button {
                downloads.download(video)
            } label: {
                Label("Download", systemImage: "arrow.down.circle")
            }
            Button {
                downloads.download(video, audioOnly: true)
            } label: {
                Label("Download audio only", systemImage: "arrow.down.circle.dotted")
            }
        case .queued:
            Button(role: .destructive) {
                downloads.remove(video)
            } label: {
                Label("Cancel download", systemImage: "xmark.circle")
            }
        case .failed:
            Button {
                downloads.download(video)
            } label: {
                Label("Try downloading again", systemImage: "arrow.clockwise")
            }
            Button(role: .destructive) {
                downloads.remove(video)
            } label: {
                Label("Cancel download", systemImage: "xmark.circle")
            }
        case .saved:
            Button(role: .destructive) {
                downloads.remove(video)
            } label: {
                Label("Delete download", systemImage: "trash")
            }
        case .smart:
            Button {
                downloads.keep(video)
            } label: {
                Label("Keep downloaded", systemImage: "pin")
            }
            Button(role: .destructive) {
                downloads.remove(video)
            } label: {
                Label("Delete download", systemImage: "trash")
            }
        }
    }
}
