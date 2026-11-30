import SwiftUI

/// "1.2M", "184K".
enum CountText {
    static func compact(_ n: UInt64) -> String {
        Int(n).formatted(.number.notation(.compactName))
    }
}

/// A video's views, likes, estimated dislikes, publish date and description, loaded
/// from the core when shown (never for videos merely listed). Part of `VideoDetails`:
/// the Mac's inspector, Vision Pro's watch window and the phone's Details sheet.
struct VideoInfoView: View {
    @Environment(AppModel.self) private var model
    let video: Video
    /// Wait this long before fetching (the Mac's inspector, so arrowing through the
    /// grid doesn't fetch every video passed).
    var delay: Duration = .zero

    private enum Phase {
        case loading, loaded(VideoInfo), failed, offline
    }

    @State private var phase = Phase.loading
    @State private var attempt = 0
    @State private var expanded = false
    /// The description's height at six lines and in full: "Show more" only when
    /// six lines cut it off.
    @State private var shownHeight: CGFloat = 0
    @State private var fullHeight: CGFloat = 0

    private static let dislikeNote = "Estimated by Return YouTube Dislike"
    private static let seekScheme = "ytlite-seek"

    var body: some View {
        Group {
            switch phase {
            case .loading:
                ProgressView()
                    .controlSize(.small)
                    .frame(maxWidth: .infinity, alignment: .leading)
            case .failed:
                HStack(spacing: 10) {
                    Text("Couldn't load details").foregroundStyle(.secondary)
                    Button("Retry") { attempt += 1 }
                        .buttonStyle(.borderless)
                }
            case .offline:
                Text("Details need a connection").foregroundStyle(.secondary)
            case .loaded(let info):
                loaded(info)
            }
        }
        .font(.subheadline)
        .task(id: attempt) { await load() }
    }

    private func load() async {
        phase = .loading
        if delay > .zero {
            try? await Task.sleep(for: delay)
        }
        // A newer video (or Retry) replaced this task: its result isn't wanted.
        guard !Task.isCancelled else { return }
        do {
            let info = try await model.videoInfo(video.id)
            guard !Task.isCancelled else { return }
            phase = .loaded(info)
        } catch {
            guard !Task.isCancelled else { return }
            let online = await Conditions.isOnline()
            guard !Task.isCancelled else { return }
            phase = online ? .failed : .offline
        }
    }

    @ViewBuilder
    private func loaded(_ info: VideoInfo) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            stats(info)
            if let date = info.dateText {
                Text(date).foregroundStyle(.secondary)
            }
            description(info.description)
        }
    }

    // MARK: Stats

    @ViewBuilder
    private func stats(_ info: VideoInfo) -> some View {
        let items: [(text: String, note: String?)] = [
            // A live stream's count is the people watching it now.
            info.views.map { ("\(CountText.compact($0)) \(video.live ? "watching" : "views")", nil) },
            info.likes.map { ("\(CountText.compact($0)) likes", nil) },
            info.dislikes.map { ("~\(CountText.compact($0)) dislikes", Self.dislikeNote) },
        ].compactMap { $0 }
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                        if index > 0 { Text("·").foregroundStyle(.secondary) }
                        Text(item.text)
                            .help(item.note ?? "")
                            .accessibilityHint(item.note ?? "")
                    }
                }
                .fontWeight(.medium)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
                if let likes = info.likes, let dislikes = info.dislikes, likes + dislikes > 0 {
                    let share = Double(likes) / Double(likes + dislikes)
                    RatioBar(share: share)
                    HStack {
                        Text("\((share * 100).formatted(.number.precision(.fractionLength(1))))% liked")
                        Spacer()
                        Text(Self.dislikeNote)
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                } else if info.dislikes != nil {
                    Text(Self.dislikeNote).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    // MARK: Description

    @ViewBuilder
    private func description(_ parts: [DescriptionPart]) -> some View {
        let text = parts.map(\.text).joined()
        if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text(attributed(parts))
                    .textSelection(.enabled)
                    .lineLimit(expanded ? nil : 6)
                    .fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { shownHeight = $0 }
                    .background(alignment: .top) {
                        // The whole description at the same width, unseen: is six lines enough?
                        Text(attributed(parts))
                            .fixedSize(horizontal: false, vertical: true)
                            .hidden()
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fullHeight = $0 }
                    }
                    .environment(\.openURL, OpenURLAction { url in
                        guard url.scheme == Self.seekScheme else { return .systemAction }
                        if let secs = Double(url.absoluteString.dropFirst(Self.seekScheme.count + 1)) {
                            model.seek(video, to: secs)
                        }
                        return .handled
                    })
                if expanded || fullHeight > shownHeight + 1 {
                    Button(expanded ? "Show less" : "Show more") { expanded.toggle() }
                        .buttonStyle(.borderless)
                        .font(.callout.weight(.medium))
                }
            }
            .font(.callout)
        }
    }

    /// Web links open in the browser; timestamps (`ytlite-seek:<secs>`) go to `seek`.
    private func attributed(_ parts: [DescriptionPart]) -> AttributedString {
        var out = AttributedString()
        for part in parts {
            var piece = AttributedString(part.text)
            switch part.link {
            case .url(let url):
                piece.link = URL(string: url)
            case .seek(let secs):
                piece.link = URL(string: "\(Self.seekScheme):\(secs)")
            case nil:
                break
            }
            out += piece
        }
        return out
    }
}

/// The share of ratings that are likes: a thin bar, the dislike end never vanishing.
private struct RatioBar: View {
    let share: Double

    var body: some View {
        GeometryReader { geometry in
            HStack(spacing: 2) {
                Capsule()
                    .fill(.primary.opacity(0.75))
                    .frame(width: max(geometry.size.width * min(share, 0.99) - 1, 2))
                Capsule().fill(.quaternary)
            }
        }
        .frame(height: 4)
        .accessibilityElement()
        .accessibilityLabel("\(Int((share * 100).rounded())) percent liked")
    }
}
