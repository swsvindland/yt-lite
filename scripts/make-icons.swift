#!/usr/bin/env swift
// Draws the yt-lite app icon (a white play glyph on brand red) and writes it:
//
//   ios/YtLite/Assets.xcassets/AppIcon.appiconset/AppIcon.png   full-bleed square
//
// The `rounded` shape (a rounded square with margins, as macOS and Windows icons
// want) is kept for the Mac and Windows apps to use. The Android launcher icon is
// a vector drawable with the same play path
// (android/app/src/main/res/drawable/ic_launcher_foreground.xml).
//
//     swift scripts/make-icons.swift
import AppKit
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let red = CGColor(srgbRed: 1, green: 0, blue: 0x33 / 255.0, alpha: 1)
let white = CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1)

/// Lucide's "play" (24-unit box), filled: a
/// triangle with corner radius 2. Vertices are where its edges meet.
func playPath(in box: CGRect) -> CGPath {
    let s = box.width / 24
    // y grows downward in the icon's 24-unit box; flip into CoreGraphics.
    func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: box.minX + x * s, y: box.maxY - y * s) }
    let top = p(5, 1.517), tip = p(22.97, 12), bottom = p(5, 22.483)
    let path = CGMutablePath()
    path.move(to: p(5, 12))
    path.addArc(tangent1End: top, tangent2End: tip, radius: 2 * s)
    path.addArc(tangent1End: tip, tangent2End: bottom, radius: 2 * s)
    path.addArc(tangent1End: bottom, tangent2End: top, radius: 2 * s)
    path.closeSubpath()
    return path
}

enum Shape {
    /// iOS: the system masks the corners.
    case fullBleed
    /// A rounded square inset by `margin` (fraction of the size), corner
    /// radius as a fraction of the square.
    case rounded(margin: CGFloat, radius: CGFloat, shadow: Bool)
}

func render(size: Int, shape: Shape) -> CGImage {
    let alpha: CGImageAlphaInfo = { if case .fullBleed = shape { return .noneSkipLast } else { return .premultipliedLast } }()
    let ctx = CGContext(
        data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: alpha.rawValue
    )!
    let full = CGRect(x: 0, y: 0, width: size, height: size)
    var body = full
    switch shape {
    case .fullBleed:
        ctx.setFillColor(red)
        ctx.fill(full)
    case let .rounded(margin, radius, shadow):
        body = full.insetBy(dx: CGFloat(size) * margin, dy: CGFloat(size) * margin)
        let r = body.width * radius
        let rounded = CGPath(roundedRect: body, cornerWidth: r, cornerHeight: r, transform: nil)
        ctx.saveGState()
        if shadow {
            ctx.setShadow(
                offset: CGSize(width: 0, height: -CGFloat(size) * 0.01), blur: CGFloat(size) * 0.025,
                color: CGColor(gray: 0, alpha: 0.3)
            )
        }
        ctx.addPath(rounded)
        ctx.setFillColor(red)
        ctx.fillPath()
        ctx.restoreGState()
    }
    // The glyph's 24-unit box spans 52% of the icon body (Lucide centers it optically).
    let side = body.width * 0.52
    let box = CGRect(x: body.midX - side / 2, y: body.midY - side / 2, width: side, height: side)
    ctx.addPath(playPath(in: box))
    ctx.setFillColor(white)
    ctx.fillPath()
    return ctx.makeImage()!
}

func pngData(_ image: CGImage) -> Data {
    let data = NSMutableData()
    let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, image, nil)
    CGImageDestinationFinalize(dest)
    return data as Data
}

func write(_ data: Data, _ path: String) throws {
    let url = URL(fileURLWithPath: path)
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: url)
    print("wrote \(path)")
}

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().path
FileManager.default.changeCurrentDirectoryPath(root)

// iOS: one 1024 px opaque icon; Xcode derives the other sizes.
let catalog = "ios/YtLite/Assets.xcassets"
try write(Data(#"{ "info" : { "author" : "xcode", "version" : 1 } }"#.utf8), "\(catalog)/Contents.json")
try write(Data("""
{
  "images" : [
    { "filename" : "AppIcon.png", "idiom" : "universal", "platform" : "ios", "size" : "1024x1024" }
  ],
  "info" : { "author" : "xcode", "version" : 1 }
}
""".utf8), "\(catalog)/AppIcon.appiconset/Contents.json")
try write(pngData(render(size: 1024, shape: .fullBleed)), "\(catalog)/AppIcon.appiconset/AppIcon.png")
