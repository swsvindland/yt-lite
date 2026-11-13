import SwiftUI

#if canImport(UIKit)
import UIKit

/// UIImage on iPhone, iPad and Vision Pro; NSImage on the Mac.
typealias PlatformImage = UIImage
#else
import AppKit

typealias PlatformImage = NSImage
#endif

extension Image {
    init(platformImage: PlatformImage) {
        #if canImport(UIKit)
        self.init(uiImage: platformImage)
        #else
        self.init(nsImage: platformImage)
        #endif
    }
}

extension PlatformImage {
    /// Decoded from JPEG/PNG data off the main thread, ready to draw.
    static func decoded(_ data: Data) async -> PlatformImage? {
        #if canImport(UIKit)
        return await UIImage(data: data)?.byPreparingForDisplay()
        #else
        // Decoding now (not on first draw) keeps scrolling smooth, as on iOS.
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(
                  source, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary
              ) else { return nil }
        return NSImage(cgImage: cgImage, size: NSSize(width: cgImage.width, height: cgImage.height))
        #endif
    }

    /// Bytes once decoded, for NSCache.
    var decodedCost: Int? {
        #if canImport(UIKit)
        return cgImage.map { $0.bytesPerRow * $0.height }
        #else
        return cgImage(forProposedRect: nil, context: nil, hints: nil).map { $0.bytesPerRow * $0.height }
        #endif
    }
}

/// When the app leaves the screen and comes back. iPhone, iPad and Vision Pro suspend apps
/// in the background; a Mac app keeps running behind other windows, so there these are
/// quitting (save everything) and nothing.
enum AppLifecycle {
    static var didEnterBackground: Notification.Name {
        #if canImport(UIKit)
        UIApplication.didEnterBackgroundNotification
        #else
        NSApplication.willTerminateNotification
        #endif
    }

    /// nil on the Mac.
    static var willEnterForeground: Notification.Name? {
        #if canImport(UIKit)
        UIApplication.willEnterForegroundNotification
        #else
        nil
        #endif
    }

    @MainActor
    static var isInBackground: Bool {
        #if canImport(UIKit)
        UIApplication.shared.applicationState == .background
        #else
        false
        #endif
    }
}

extension ToolbarItemPlacement {
    /// The navigation bar's trailing end on iPhone and iPad; the window toolbar on the Mac.
    static var trailingBar: ToolbarItemPlacement {
        #if os(macOS)
        .primaryAction
        #else
        .topBarTrailing
        #endif
    }
}

extension SearchFieldPlacement {
    /// Always visible under the title on iPhone and iPad; in the toolbar on the Mac.
    static var screen: SearchFieldPlacement {
        #if os(macOS)
        .toolbar
        #else
        .navigationBarDrawer(displayMode: .always)
        #endif
    }
}

extension View {
    /// A small title in the bar (channel pages). The Mac's window title is always small.
    @ViewBuilder func inlineNavigationTitle() -> some View {
        #if os(macOS)
        self
        #else
        navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

/// Puts text on the clipboard (Copy link).
@MainActor
func copyToClipboard(_ text: String) {
    #if os(macOS)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
    #else
    UIPasteboard.general.string = text
    #endif
}

extension Video {
    var watchURL: URL { URL(string: "https://www.youtube.com/watch?v=\(id)")! }

    /// Where it was stopped, in seconds, if partway.
    var resumeSecs: Double? {
        guard let progress, progress > 0, progress < 1, let secs = durationSecs, secs > 0 else { return nil }
        return progress * Double(secs)
    }
}

/// "12:58", "1:52:30".
func clockText(_ secs: Double) -> String {
    guard secs.isFinite, secs > 0 else { return "0:00" }
    let s = Int(secs)
    return s >= 3600
        ? String(format: "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60)
        : String(format: "%d:%02d", s / 60, s % 60)
}

/// Words for this device, in help text.
enum ThisDevice {
    /// "iPhone", "iPad", "Mac", "Apple Vision Pro".
    @MainActor
    static var name: String {
        #if os(macOS)
        "Mac"
        #elseif os(visionOS)
        "Apple Vision Pro"
        #else
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #endif
    }

    /// How you get a video's menu: "Long-press" or "Right-click".
    static var menuGesture: String {
        #if os(macOS)
        "Right-click"
        #else
        "Long-press"
        #endif
    }
}

extension Color {
    /// Tint for neutral bordered buttons (chips): the label color on iPhone, iPad and the
    /// Mac. On Vision Pro a tinted bordered button fills with its tint, so none there: the
    /// system's glass buttons.
    static var neutralChip: Color? {
        #if os(visionOS)
        nil
        #else
        .primary
        #endif
    }

    /// Unselected Explore topics: the original grey, except on Vision Pro (see `neutralChip`).
    static var unselectedChip: Color? {
        #if os(visionOS)
        nil
        #else
        .secondary
        #endif
    }
}
