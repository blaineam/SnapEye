import Foundation
import CoreGraphics
import ScreenCaptureKit

/// Real capture through ScreenCaptureKit. HDR displays are captured as their SDR rendition
/// (ScreenCaptureKit tone-maps for an SDR configuration), so stills and video are always sRGB-correct.
public struct SCKCaptureSource: CaptureSource {
    public init() {}
    public var permissionGranted: Bool { CGPreflightScreenCaptureAccess() }

    public static func requestPermission() -> Bool { CGRequestScreenCaptureAccess() }

    public func screenshot(_ target: CaptureTarget, showCursor: Bool) async throws -> CGImage {
        guard permissionGranted else { throw CaptureError.permissionDenied }
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        let filter: SCContentFilter
        var source: CGRect?
        switch target {
        case .display(let id):
            guard let d = content.displays.first(where: { $0.displayID == id }) ?? content.displays.first else { throw CaptureError.noSuchTarget }
            filter = SCContentFilter(display: d, excludingWindows: [])
        case .region(let id, let rect):
            guard let d = content.displays.first(where: { $0.displayID == id }) ?? content.displays.first else { throw CaptureError.noSuchTarget }
            filter = SCContentFilter(display: d, excludingWindows: [])
            let scale = CGFloat(SCShareableContent.info(for: filter).pointPixelScale)
            source = CGRect(x: CGFloat(rect.x) / scale, y: CGFloat(rect.y) / scale, width: CGFloat(rect.width) / scale, height: CGFloat(rect.height) / scale)
        case .window(let id):
            guard let w = content.windows.first(where: { $0.windowID == id }) else { throw CaptureError.noSuchTarget }
            filter = SCContentFilter(desktopIndependentWindow: w)
        }
        let info = SCShareableContent.info(for: filter)
        let cfg = SCStreamConfiguration()
        let scale = CGFloat(info.pointPixelScale)
        if let s = source { cfg.sourceRect = s; cfg.width = Int(s.width * scale); cfg.height = Int(s.height * scale) }
        else { cfg.width = Int(info.contentRect.width * scale); cfg.height = Int(info.contentRect.height * scale) }
        cfg.showsCursor = showCursor
        cfg.captureResolution = .best
        return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
    }

    /// A window or display the user chose in the system picker (`SCContentSharingPicker`).
    public func screenshot(filter: SCContentFilter, showCursor: Bool) async throws -> CGImage {
        let info = SCShareableContent.info(for: filter)
        let cfg = SCStreamConfiguration()
        let scale = CGFloat(info.pointPixelScale)
        cfg.width = Int(info.contentRect.width * scale); cfg.height = Int(info.contentRect.height * scale)
        cfg.showsCursor = showCursor
        return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
    }
}
