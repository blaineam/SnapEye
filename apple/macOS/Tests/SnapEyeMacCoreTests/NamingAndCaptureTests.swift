import XCTest
import CoreGraphics
@testable import SnapEyeMacCore

final class MemStore: FileStore, @unchecked Sendable {
    var files: [URL: Data] = [:]
    func exists(_ url: URL) -> Bool { files[url] != nil }
    func write(_ data: Data, to url: URL) throws { files[url] = data }
}
final class Clip: PasteboardSink, @unchecked Sendable { var png: Data?; func put(png: Data) { self.png = png } }

final class NamingAndCaptureTests: XCTestCase {
    func testUniqueSuffixes() {
        let d = URL(fileURLWithPath: "/d")
        let taken: Set<String> = ["/d/a.png", "/d/a (2).png"]
        XCTAssertEqual(Naming.uniqueURL(dir: d, name: "a.png") { taken.contains($0.path) }.path, "/d/a (3).png")
    }
    func testSuffixedDoesNotStack() {
        XCTAssertEqual(Naming.suffixedName("Clip.mp4", suffix: " trimmed") { _ in false }, "Clip trimmed.mp4")
        XCTAssertEqual(Naming.suffixedName("Clip trimmed.mp4", suffix: " trimmed") { $0 == "Clip trimmed.mp4" }, "Clip trimmed 2.mp4")
    }

    private func service(_ store: MemStore, granted: Bool = true, clip: Clip? = nil) -> CaptureService {
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        return CaptureService(source: FakeCaptureSource(width: 300, height: 200, granted: granted), store: store, pasteboard: clip,
                              desktop: URL(fileURLWithPath: "/Desk"), now: { date }, sleep: { _ in })
    }

    func testFullScreenToDesktopWithAppleStyleName() async throws {
        let store = MemStore()
        let r = try await service(store).capture(.display(id: 1), settings: Settings())
        XCTAssertEqual(r.width, 300); XCTAssertEqual(r.height, 200)
        let u = try XCTUnwrap(r.url)
        XCTAssertEqual(u.deletingLastPathComponent().path, "/Desk")
        XCTAssertTrue(u.lastPathComponent.hasPrefix("SnapEye 20") && u.lastPathComponent.hasSuffix(".png"), u.lastPathComponent)
        XCTAssertEqual(Array(try XCTUnwrap(store.files[u]).prefix(4)), [0x89, 0x50, 0x4E, 0x47])
    }
    func testSecondCaptureInSameSecondGetsSuffix() async throws {
        let store = MemStore(); let s = service(store)
        let a = try await s.capture(.display(id: 1), settings: Settings()).url!
        let b = try await s.capture(.display(id: 1), settings: Settings()).url!
        XCTAssertNotEqual(a, b); XCTAssertTrue(b.lastPathComponent.contains("(2)"))
    }
    func testRegionIsCroppedAndPixelsMatch() async throws {
        var st = Settings(); st.destination = .folder; st.folder = "/Shots"
        let store = MemStore()
        let r = try await service(store).capture(.region(display: 1, rect: PixelRect(x: 10, y: 20, width: 50, height: 40)), settings: st)
        XCTAssertEqual(r.width, 50); XCTAssertEqual(r.height, 40)
        XCTAssertEqual(r.url?.deletingLastPathComponent().path, "/Shots")
        // Decode the written file and check pixel (0,0) is source pixel (10,20) -> (10, 20, 128).
        let src = CGImageSourceCreateWithData(store.files[r.url!]! as CFData, nil)!
        let img = CGImageSourceCreateImageAtIndex(src, 0, nil)!
        XCTAssertEqual(img.width, 50)
        let px = pixel(img, 0, 0)
        XCTAssertEqual(px.0, 10); XCTAssertEqual(px.1, 20); XCTAssertEqual(px.2, 128)
    }
    func testRegionHangingOffEdgeIsClamped() async throws {
        let r = try await service(MemStore()).capture(.region(display: 1, rect: PixelRect(x: 280, y: 180, width: 100, height: 100)), settings: Settings())
        XCTAssertEqual(r.width, 20); XCTAssertEqual(r.height, 20)
    }
    func testClipboardWritesNoFile() async throws {
        var st = Settings(); st.destination = .clipboard
        let store = MemStore(), clip = Clip()
        let r = try await service(store, clip: clip).capture(.display(id: 1), settings: st)
        XCTAssertNil(r.url); XCTAssertTrue(store.files.isEmpty); XCTAssertNotNil(clip.png)
    }
    func testJPEGAndWebPFallback() async throws {
        var st = Settings(); st.imageFormat = .jpeg
        let store = MemStore()
        let u = try await service(store).capture(.display(id: 1), settings: st).url!
        XCTAssertEqual(u.pathExtension, "jpg"); XCTAssertEqual(Array(store.files[u]!.prefix(2)), [0xFF, 0xD8])
        st.imageFormat = .webp
        let w = try await service(store).capture(.display(id: 1), settings: st).url!
        // Where ImageIO cannot encode WebP the file is PNG with a .png name, never a mislabelled file.
        XCTAssertEqual(w.pathExtension, ImageWriter.supports(.webp) ? "webp" : "png")
    }
    func testPermissionDeniedIsReportedNotCrashed() async {
        do { _ = try await service(MemStore(), granted: false).capture(.display(id: 1), settings: Settings()); XCTFail() }
        catch { XCTAssertEqual(error as? CaptureError, .permissionDenied) }
    }
    func testCountdownIsWaitedBeforeCapturing() async throws {
        final class Box: @unchecked Sendable { var waited: TimeInterval = 0 }
        let box = Box()
        let s = CaptureService(source: FakeCaptureSource(), store: MemStore(), desktop: URL(fileURLWithPath: "/D"), sleep: { box.waited = $0 })
        var st = Settings(); st.captureDelaySeconds = 3
        _ = try await s.capture(.display(id: 1), settings: st)
        XCTAssertEqual(box.waited, 3.25)
    }

    func pixel(_ img: CGImage, _ x: Int, _ y: Int) -> (UInt8, UInt8, UInt8) {
        var d = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &d, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(img, in: CGRect(x: -x, y: -(img.height - 1 - y), width: img.width, height: img.height))
        return (d[0], d[1], d[2])
    }
}
