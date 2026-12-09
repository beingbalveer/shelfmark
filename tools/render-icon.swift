// Render an SVG through WebKit so the V2 app icon keeps its filters, soft
// shadows, and transparent canvas. WebKit is the same native renderer Safari
// uses; it is invoked by tools/render-icon.sh for the 1024px master.
//
// usage: render-icon <input.svg> <size> <output.png>
//
// qlmanage was also evaluated: it renders the SVG at 1024 but composites the
// transparent canvas onto white, which puts a white box behind the logo on
// dark surfaces. WebKit preserves alpha.

import AppKit
import Foundation
import ImageIO
import UniformTypeIdentifiers
import WebKit

let args = CommandLine.arguments
guard args.count == 4, let pixelSize = Int(args[2]), pixelSize > 0 else {
    fputs("usage: render-icon <input.svg> <size> <output.png>\n", stderr)
    exit(2)
}
let inputURL = URL(fileURLWithPath: args[1])
let outputURL = URL(fileURLWithPath: args[3])
let side = CGFloat(pixelSize)

let svg = try String(contentsOf: inputURL, encoding: .utf8)
let html = """
<!doctype html>
<html><head><meta charset="utf-8"><style>
html, body { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; background: transparent; }
svg { display: block; width: 100% !important; height: 100% !important; }
</style></head><body>\(svg)</body></html>
"""
let tempURL = FileManager.default.temporaryDirectory
    .appendingPathComponent("shelfmark-icon-\(UUID().uuidString).html")
try html.write(to: tempURL, atomically: true, encoding: .utf8)

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

let web = WKWebView(frame: NSRect(x: 0, y: 0, width: side, height: side))
web.setValue(false, forKey: "drawsBackground")
if #available(macOS 12.0, *) {
    web.underPageBackgroundColor = .clear
}
let window = NSWindow(
    contentRect: NSRect(x: -10000, y: -10000, width: side, height: side),
    styleMask: [.borderless],
    backing: .buffered,
    defer: false
)
window.contentView = web
window.orderBack(nil)

func finish(_ image: NSImage?) {
    guard let image,
          let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil),
          let destination = CGImageDestinationCreateWithURL(
              outputURL as CFURL, UTType.png.identifier as CFString, 1, nil
          ) else {
        fputs("failed to snapshot \(inputURL.path)\n", stderr)
        exit(1)
    }
    CGImageDestinationAddImage(destination, cgImage, nil)
    guard CGImageDestinationFinalize(destination) else {
        fputs("failed to write \(outputURL.path)\n", stderr)
        exit(1)
    }
    try? FileManager.default.removeItem(at: tempURL)
    exit(0)
}

final class NavigationDelegate: NSObject, WKNavigationDelegate {
    let pixels: Int
    init(pixels: Int) { self.pixels = pixels }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            let configuration = WKSnapshotConfiguration()
            configuration.rect = CGRect(x: 0, y: 0, width: CGFloat(self.pixels), height: CGFloat(self.pixels))
            configuration.snapshotWidth = NSNumber(value: Double(self.pixels))
            configuration.afterScreenUpdates = true
            webView.takeSnapshot(with: configuration) { image, error in
                if let error {
                    fputs("snapshot error: \(error)\n", stderr)
                }
                finish(image)
            }
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fputs("load failed: \(error)\n", stderr)
        exit(1)
    }
}

let delegate = NavigationDelegate(pixels: pixelSize)
web.navigationDelegate = delegate
web.loadFileURL(tempURL, allowingReadAccessTo: tempURL.deletingLastPathComponent())
RunLoop.main.run(until: Date(timeIntervalSinceNow: 20))
fputs("timed out rendering \(inputURL.path)\n", stderr)
exit(1)
