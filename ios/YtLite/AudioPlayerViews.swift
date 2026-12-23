import SwiftUI

/// What's playing as audio only, above the tab bar (or under the grid, with a sidebar).
/// Tap it for the full player.
struct MiniPlayer: View {
    /// In iOS 26's tab bar accessory, which draws its own background.
    var inTabBar = false
    @State private var audio = AudioPlayer.shared

    var body: some View {
        if let video = audio.current {
            if inTabBar {
                content(video)
            } else {
                VStack(spacing: 0) {
                    content(video)
                        .padding(.vertical, 6)
                    ProgressView(value: video.live ? 0 : fraction)
                        .progressViewStyle(.linear)
                        .tint(.red)
                        .accessibilityHidden(true)
                }
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
                .clipShape(RoundedRectangle(cornerRadius: 16))
                .padding(.horizontal, 12)
                .padding(.bottom, 4)
            }
        }
    }

    private var fraction: Double {
        audio.duration > 0 ? min(max(audio.elapsed / audio.duration, 0), 1) : 0
    }

    private func content(_ video: Video) -> some View {
        HStack(spacing: 0) {
            Button {
                audio.showsPlayer = true
            } label: {
                HStack(spacing: 10) {
                    Thumbnail(url: video.thumbnailURL, fallback: video.coverURL)
                        .frame(width: 57, height: 32)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    VStack(alignment: .leading, spacing: 1) {
                        Text(video.title).font(.footnote.weight(.semibold))
                        Text(video.live ? "LIVE · \(video.channel)" : "\(clockText(audio.elapsed)) / \(clockText(audio.duration)) · \(video.channel)")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                    .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .accessibilityLabel("\(video.title), \(video.channel)")
            .accessibilityHint("Opens the player")

            PlayPauseButton(size: 20).frame(width: 44, height: 44)
            Button {
                audio.skip(30)
            } label: {
                Image(systemName: "goforward.30").frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .accessibilityLabel("Skip forward 30 seconds")
            Button {
                audio.stop()
            } label: {
                Image(systemName: "xmark")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 40, height: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Stop")
        }
        .buttonStyle(.plain)
        .padding(.leading, 12)
        .padding(.trailing, 4)
    }
}

private struct PlayPauseButton: View {
    let size: CGFloat
    @State private var audio = AudioPlayer.shared

    var body: some View {
        Button {
            audio.togglePlay()
        } label: {
            Image(systemName: audio.isPlaying ? "pause.fill" : "play.fill")
                .font(.system(size: size))
                .contentTransition(.symbolEffect(.replace))
                .frame(minWidth: 44, maxWidth: .infinity, minHeight: 44, maxHeight: .infinity)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(audio.isPlaying ? "Pause" : "Play")
    }
}

/// The full audio player: scrub, skip, or switch to the picture.
struct AudioPlayerSheet: View {
    @Environment(AppModel.self) private var model
    @State private var audio = AudioPlayer.shared
    /// Where the slider is being dragged to.
    @State private var dragging: Double?

    var body: some View {
        // (It stays for a moment after playback stopped, on its way out.)
        VStack(spacing: 22) {
            if let video = audio.current {
                Thumbnail(url: video.coverURL, fallback: video.thumbnailURL)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 14))
                    .frame(maxWidth: 420)
                    .accessibilityHidden(true)
                VStack(spacing: 4) {
                    Text(video.title)
                        .font(.headline)
                        .lineLimit(2)
                        .multilineTextAlignment(.center)
                    Text(video.channel).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                }
                if video.live {
                    Text("LIVE").font(.caption.weight(.bold)).foregroundStyle(.red)
                } else {
                    scrubber
                }
                controls(live: video.live)
                Button {
                    // On from here, with the picture.
                    model.play(video, audioOnly: false, startAt: video.live ? nil : dragging ?? audio.elapsed)
                } label: {
                    Label("Watch the video", systemImage: "play.rectangle")
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.capsule)
                .tint(.neutralChip)
            }
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 28)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        #if os(macOS)
        .frame(width: 440, height: 520)
        .overlay(alignment: .topTrailing) {
            Button("Done") { audio.showsPlayer = false }
                .keyboardShortcut(.cancelAction)
                .padding(12)
        }
        #else
        .presentationDetents([.fraction(0.7), .large])
        .presentationDragIndicator(.visible)
        #endif
    }

    private var scrubber: some View {
        let position = dragging ?? audio.elapsed
        return VStack(spacing: 2) {
            Slider(
                value: Binding(get: { min(position, audio.duration) }, set: { dragging = $0 }),
                in: 0...max(audio.duration, 1)
            ) { editing in
                if !editing { seekToDragged() }
            }
            .tint(.red)
            // iOS 27.3's slider doesn't say when it's let go of (seen in the simulator, with
            // nothing but a Slider), so it also counts once it has stopped moving.
            .task(id: dragging) {
                guard dragging != nil, (try? await Task.sleep(for: .milliseconds(300))) != nil else { return }
                seekToDragged()
            }
            // VoiceOver: a time rather than a fraction, and steps that suit a long episode.
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Position")
            .accessibilityValue("\(clockText(position)) of \(clockText(audio.duration))")
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: audio.skip(30)
                case .decrement: audio.skip(-15)
                @unknown default: break
                }
            }
            HStack {
                Text(clockText(position))
                Spacer()
                Text("-" + clockText(max(audio.duration - position, 0)))
            }
            .font(.caption)
            .monospacedDigit()
            .foregroundStyle(.secondary)
            .accessibilityHidden(true)
        }
    }

    private func seekToDragged() {
        guard let to = dragging else { return }
        audio.seek(to: to)
        dragging = nil
    }

    private func controls(live: Bool) -> some View {
        HStack(spacing: 36) {
            if !live {
                skipButton("gobackward.15", by: -15, label: "Skip back 15 seconds")
            }
            PlayPauseButton(size: 40).frame(width: 72, height: 72)
            if !live {
                skipButton("goforward.30", by: 30, label: "Skip forward 30 seconds")
            }
        }
        .buttonStyle(.plain)
    }

    private func skipButton(_ symbol: String, by seconds: Double, label: String) -> some View {
        Button {
            audio.skip(seconds)
        } label: {
            Image(systemName: symbol)
                .font(.system(size: 28))
                .frame(width: 56, height: 56)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(label)
    }
}
