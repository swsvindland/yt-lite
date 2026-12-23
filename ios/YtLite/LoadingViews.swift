import SwiftUI

/// Where videos will be, while the first ones load.
struct VideoGridPlaceholder: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dim = false

    var body: some View {
        LazyVGrid(columns: VideoGrid.columns, spacing: VideoGrid.rowSpacing) {
            ForEach(0..<6, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 8) {
                    RoundedRectangle(cornerRadius: 12).aspectRatio(16 / 9, contentMode: .fit)
                    RoundedRectangle(cornerRadius: 4).frame(height: 14).padding(.trailing, 40)
                    RoundedRectangle(cornerRadius: 4).frame(width: 150, height: 11)
                }
            }
        }
        .foregroundStyle(.quaternary)
        .padding(.horizontal)
        .opacity(dim ? 0.5 : 1)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.8).repeatForever(autoreverses: true), value: dim)
        .onAppear { dim = true }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Loading")
    }
}

/// Centered icon + text for empty and error states, with a way to try again.
struct EmptyState: View {
    let icon: String
    let title: String
    let message: String
    var retry: (() -> Void)?

    var body: some View {
        ContentUnavailableView {
            Label(title, systemImage: icon)
        } description: {
            Text(message)
        } actions: {
            if let retry {
                Button("Try again", action: retry)
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
                    .tint(.neutralChip)
            }
        }
        .padding(.top, 80)
    }
}

/// Above a list that couldn't be brought up to date.
struct RefreshFailure: View {
    let message: String
    let retry: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
            VStack(alignment: .leading, spacing: 1) {
                Text("Couldn't refresh").font(.subheadline.weight(.semibold))
                Text(message).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            Spacer(minLength: 0)
            Button("Retry", action: retry)
                .buttonStyle(.bordered)
                .buttonBorderShape(.capsule)
                .tint(.neutralChip)
        }
        .padding(12)
        .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 12))
        .padding(.horizontal)
        .padding(.top, 8)
    }
}

extension View {
    /// Re-reads a list when watched state, progress or downloads change: at once while it's
    /// on screen, otherwise when it's back (from another tab or sidebar section).
    func reloadsWithLists(_ reload: @escaping () async -> Void) -> some View {
        modifier(ListReload(reload: reload))
    }
}

private struct ListReload: ViewModifier {
    @Environment(AppModel.self) private var model
    let reload: () async -> Void
    @State private var visible = false
    /// The version last shown. The first appearance loads by itself.
    @State private var shown: Int?

    func body(content: Content) -> some View {
        content
            .onAppear {
                visible = true
                if shown == nil { shown = model.listsVersion }
                update()
            }
            .onDisappear { visible = false }
            .onChange(of: model.listsVersion) { update() }
    }

    private func update() {
        guard visible, shown != model.listsVersion else { return }
        shown = model.listsVersion
        Task { await reload() }
    }
}
