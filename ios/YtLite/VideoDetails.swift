import SwiftUI

/// One video's details and actions: the Mac's inspector (`VideoInspector`), under the
/// player Vision Pro's watch window (`WatchPage`), and the phone's Details sheet. Follows
/// the design's Desktop details pane; views, likes, dislikes and the description load
/// in `VideoInfoView`.
struct VideoDetails: View {
    @Environment(AppModel.self) private var model
    @Environment(SplitNavigation.self) private var navigation: SplitNavigation?
    let video: Video
    /// Under the player (Vision Pro's watch window): no thumbnail or play buttons.
    var inPlayer = false
    /// In the Mac's inspector, which follows the selection: wait for it to settle.
    var inInspector = false

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            if !inPlayer {
                Thumbnail(url: video.coverURL, fallback: video.thumbnailURL)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .overlay(alignment: .bottom) {
                        if let fraction = video.progress ?? (video.watched ? 1 : nil) {
                            ProgressBar(fraction: fraction)
                        }
                    }
                    .overlay(alignment: .bottomTrailing) {
                        if let duration = video.durationText {
                            Text(duration)
                                .font(.caption.weight(.semibold))
                                .monospacedDigit()
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(video.live ? Color.red : Color.black.opacity(0.8), in: RoundedRectangle(cornerRadius: 5))
                                .foregroundStyle(.white)
                                .padding(9)
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 12))
                    .onTapGesture(count: 2) { model.play(video) }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text(video.title)
                    .font((inPlayer ? Font.title2 : .title3).weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                Text(metadata)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }

            if !inPlayer {
                playButtons
            }

            FlowLayout(spacing: 8) {
                Button {
                    model.play(video, audioOnly: true)
                } label: {
                    Label("Listen", systemImage: "headphones")
                }
                Menu {
                    DownloadActions(video: video)
                } label: {
                    Label(downloadTitle, systemImage: video.offlineBadge ?? "arrow.down.circle")
                }
                .fixedSize()
                Button {
                    model.setWatched(video, !video.watched)
                } label: {
                    Label(video.watched ? "Mark as unwatched" : "Mark as watched", systemImage: video.watched ? "eye.slash" : "eye")
                }
                if !video.channelId.isEmpty, let open = navigation?.openChannel {
                    Button {
                        open(ChannelRoute(id: video.channelId, title: video.channel))
                    } label: {
                        Label("Open channel", systemImage: "person.crop.square")
                    }
                }
                Button {
                    copyToClipboard(video.watchURL.absoluteString)
                } label: {
                    Label("Copy link", systemImage: "link")
                }
                ShareLink(item: video.watchURL)
            }
            .buttonStyle(.bordered)
            .tint(.neutralChip)

            // A new identity per video: nothing of the last video's details (its numbers,
            // "Show more", a late result) carries over to this one.
            VideoInfoView(video: video, delay: inInspector ? .milliseconds(400) : .zero)
                .id(video.id)
        }
    }

    /// Resume (or Play) and Start over.
    private var playButtons: some View {
            HStack(spacing: 8) {
                Button {
                    model.play(video)
                } label: {
                    Label(
                        video.resumeSecs.map { "Resume at \(clockText($0))" } ?? "Play",
                        systemImage: "play.fill"
                    )
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(SolidCapsuleButtonStyle())
                if video.resumeSecs != nil {
                    Button("Start over") { model.play(video, audioOnly: false, fromStart: true) }
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.capsule)
                        .tint(.neutralChip)
                }
            }
            .controlSize(.large)
    }

    private var metadata: String {
        var parts = [video.channel, video.ageText]
        if let duration = video.durationText, inPlayer { parts.append(duration) }
        if video.watched { parts.append("Watched") }
        return parts.joined(separator: " · ")
    }

    private var downloadTitle: String {
        switch video.offline {
        case .no: "Download"
        case .queued: "Downloading"
        case .failed: "Download failed"
        case .saved, .smart: "Downloaded"
        }
    }
}

#if os(macOS)
/// The Mac's right-hand column: the selected video, kept current as lists reload.
struct VideoInspector: View {
    @Environment(AppModel.self) private var model
    @Environment(SplitNavigation.self) private var navigation

    var body: some View {
        Group {
            if let video = navigation.selected {
                ScrollView {
                    VideoDetails(video: video, inInspector: true)
                        .padding(20)
                }
            } else {
                ContentUnavailableView {
                    Label("No video selected", systemImage: "play.rectangle")
                } description: {
                    Text("Click a video to see it here. Double-click to play it.")
                }
            }
        }
        // Watched, progress and download state change from elsewhere.
        .onChange(of: model.listsVersion) {
            guard let id = navigation.selected?.id else { return }
            Task {
                if let fresh = await model.videos(ids: [id])?.first, navigation.selected?.id == id {
                    navigation.selected = fresh
                }
            }
        }
    }
}
#endif

/// The design's primary action: a solid brand-red capsule (the system's prominent style
/// turns translucent pink in the Mac's inspector).
struct SolidCapsuleButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.body.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.vertical, 9)
            .padding(.horizontal, 16)
            .background(
                Capsule().fill(Color(red: 0.851, green: 0, blue: 0.169))
                    .opacity(configuration.isPressed ? 0.75 : isEnabled ? 1 : 0.4)
            )
            .contentShape(Capsule())
    }
}

/// Lays its children out in rows, wrapping like text (the details' action chips).
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        let width = rows.map(\.width).max() ?? 0
        let height = rows.map(\.height).reduce(0, +) + spacing * CGFloat(max(rows.count - 1, 0))
        return CGSize(width: proposal.width ?? width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for index in row.indices {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: .unspecified)
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private struct Row {
        var indices: [Int] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var row = Row()
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            if !row.indices.isEmpty && row.width + spacing + size.width > width {
                rows.append(row)
                row = Row()
            }
            row.width += (row.indices.isEmpty ? 0 : spacing) + size.width
            row.height = max(row.height, size.height)
            row.indices.append(index)
        }
        if !row.indices.isEmpty { rows.append(row) }
        return rows
    }
}

#if os(iOS)
/// The phone's and iPad's Details sheet (long-press → Details): the Mac inspector's
/// content, with views, likes, dislikes and the description.
struct DetailsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let video: Video

    var body: some View {
        NavigationStack {
            ScrollView {
                VideoDetails(video: video)
                    .padding()
            }
            .navigationTitle("Details")
            .navigationBarTitleDisplayMode(.inline)
            // Its own actions (Mark as watched, Download) change the video: show them.
            .onChange(of: model.listsVersion) {
                Task {
                    if let fresh = await model.videos(ids: [video.id])?.first, model.detailsVideo?.id == fresh.id {
                        model.detailsVideo = fresh
                    }
                }
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
#endif
