import AppKit
import SnapEyeKit

/// A slide deck opened by the Rust slides engine (`se_deck_*` in studio-host-ffi): .pptx, PDF, saved deck JSON.
final class SlideDeck: @unchecked Sendable {
    struct Stage: Decodable, Equatable {
        let index: Int, count: Int
        let title: String
        let next: String?
        let notes: String
        let clicks: Int
    }
    enum DeckError: Error, LocalizedError {
        case failed(String)
        var errorDescription: String? { if case .failed(let m) = self { return m }; return nil }
    }

    private var deck: OpaquePointer?
    private let lock = NSLock()

    init(data: Data) throws {
        deck = data.withUnsafeBytes { raw in
            se_deck_load(raw.bindMemory(to: UInt8.self).baseAddress, raw.count)
        }
        guard deck != nil else { throw DeckError.failed(Self.lastError() ?? tr("That file could not be opened as a deck.")) }
    }
    convenience init(url: URL) throws { try self.init(data: try Data(contentsOf: url)) }
    /// The synthetic deck the tests and the demo use: one slide per title.
    convenience init(titles: [String], notes: [String]? = nil) throws {
        let json = try JSONSerialization.data(withJSONObject: ["titles": titles, "notes": notes ?? titles.map { _ in "" }])
        try self.init(data: json)
    }
    deinit { se_deck_free(deck) }

    var count: Int { lock.lock(); defer { lock.unlock() }; return Int(se_deck_count(deck)) }

    /// Slide `index` drawn as a picture of about this size (pixels).
    func image(_ index: Int, width: Int, height: Int) -> CGImage? {
        lock.lock(); defer { lock.unlock() }
        guard let data = Self.take(se_deck_render_png(deck, index, UInt32(width), UInt32(height))),
              let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(src, 0, nil)
    }

    func stage(_ index: Int) -> Stage? {
        lock.lock(); defer { lock.unlock() }
        guard let data = Self.take(se_deck_stage_json(deck, index)) else { return nil }
        return try? JSONDecoder().decode(Stage.self, from: data)
    }

    private static func take(_ buf: SeBuf) -> Data? {
        guard buf.len > 0, let p = buf.ptr else { return nil }
        defer { se_buf_free(buf) }
        return Data(bytes: p, count: Int(buf.len))
    }
    private static func lastError() -> String? { take(se_last_error()).flatMap { String(data: $0, encoding: .utf8) } }
}

/// Slides for the presentation windows: the audience sees the current slide, the stage display sees the next one
/// (or the same one on the last slide). `current` moves with the slide controls.
final class DeckFrameSource: PresentationFrameSource, @unchecked Sendable {
    private let deck: SlideDeck
    private let lock = NSLock()
    private var index = 0
    private var cache: [String: CGImage] = [:]

    init(deck: SlideDeck) { self.deck = deck }

    var current: Int {
        get { lock.lock(); defer { lock.unlock() }; return index }
        set { lock.lock(); index = max(0, min(newValue, deck.count - 1)); lock.unlock() }
    }
    var stage: SlideDeck.Stage? { deck.stage(current) }

    func frame(for feed: PresentationFeed, pixelSize: CGSize) -> CGImage? {
        let n = deck.count
        guard n > 0 else { return nil }
        let i = current
        let shown = feed == .main ? i : min(i + 1, n - 1)
        let w = max(Int(pixelSize.width), 160), h = max(Int(pixelSize.height), 90)
        let key = "\(shown)@\(w)x\(h)"
        lock.lock(); let hit = cache[key]; lock.unlock()
        if let hit { return hit }
        guard let img = deck.image(shown, width: w, height: h) else { return nil }
        lock.lock(); if cache.count > 8 { cache.removeAll() }; cache[key] = img; lock.unlock()
        return img
    }
}
