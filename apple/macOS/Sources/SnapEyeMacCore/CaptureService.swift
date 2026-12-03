import Foundation
import CoreGraphics

public protocol PasteboardSink: Sendable { func put(png: Data) }
public protocol FileStore: Sendable {
    func exists(_ url: URL) -> Bool
    func write(_ data: Data, to url: URL) throws
}
public struct DiskStore: FileStore {
    public init() {}
    public func exists(_ url: URL) -> Bool { FileManager.default.fileExists(atPath: url.path) }
    public func write(_ data: Data, to url: URL) throws { try data.write(to: url, options: .atomic) }
}

public struct CaptureResult: Equatable {
    public var url: URL?       // nil when the destination was the clipboard
    public var width, height: Int
}

/// Screenshot pipeline: countdown, capture, encode, then Desktop / folder / clipboard.
public final class CaptureService: @unchecked Sendable {
    let source: CaptureSource, store: FileStore, pasteboard: PasteboardSink?
    let desktop: URL
    let now: @Sendable () -> Date
    let sleep: @Sendable (TimeInterval) async -> Void

    public init(source: CaptureSource, store: FileStore = DiskStore(), pasteboard: PasteboardSink? = nil,
                desktop: URL, now: @escaping @Sendable () -> Date = Date.init,
                sleep: @escaping @Sendable (TimeInterval) async -> Void = { try? await Task.sleep(nanoseconds: UInt64($0 * 1e9)) }) {
        self.source = source; self.store = store; self.pasteboard = pasteboard
        self.desktop = desktop; self.now = now; self.sleep = sleep
    }

    public func capture(_ target: CaptureTarget, settings: Settings) async throws -> CaptureResult {
        guard source.permissionGranted else { throw CaptureError.permissionDenied }
        await sleep(settings.captureWait)
        let image = try await source.screenshot(target, showCursor: settings.video.showCursor)
        return try deliver(image, settings: settings)
    }

    /// Encode and place an already captured image (also used for system-picker window captures).
    public func deliver(_ image: CGImage, settings: Settings) throws -> CaptureResult {
        if settings.destination == .clipboard {
            pasteboard?.put(png: try ImageWriter.encode(image, as: .png))
            return CaptureResult(url: nil, width: image.width, height: image.height)
        }
        let format = ImageWriter.supports(settings.imageFormat) ? settings.imageFormat : .png
        let data = try ImageWriter.encode(image, as: format)
        let dir = settings.destination == .folder ? URL(fileURLWithPath: settings.folder ?? desktop.path) : desktop
        let name = Naming.fileName(prefix: "SnapEye", stamp: .init(date: now()), ext: format.fileExtension)
        let url = Naming.uniqueURL(dir: dir, name: name, exists: store.exists)
        try store.write(data, to: url)
        return CaptureResult(url: url, width: image.width, height: image.height)
    }
}
