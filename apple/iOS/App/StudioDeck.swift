import Foundation
import StudioHostC
import SnapEyeKit

/// A slide deck opened through the shared Rust engine (`studio-host-ffi`): .pptx, PDF, a saved deck, or the
/// synthetic form `{"titles":[...],"notes":[...]}`. Wraps the C interface as a `SlideSource`.
final class StudioDeck: SlideSource, @unchecked Sendable {
    enum Failure: LocalizedError {
        case load(String)
        var errorDescription: String? { if case .load(let m) = self { return m }; return nil }
    }
    private let deck: OpaquePointer
    /// Size slides are drawn at; the audience view scales to fit.
    var renderSize = (width: UInt32(1920), height: UInt32(1080))

    init(data: Data) throws {
        let d: OpaquePointer? = data.withUnsafeBytes { raw in
            raw.bindMemory(to: UInt8.self).baseAddress.flatMap { se_deck_load($0, raw.count) }
        }
        guard let d else { throw Failure.load(StudioDeck.lastError() ?? "That deck could not be opened.") }
        deck = d
    }
    convenience init(titles: [String], notes: [String] = []) throws {
        let json = try JSONSerialization.data(withJSONObject: ["titles": titles, "notes": notes.isEmpty ? titles.map { _ in "" } : notes])
        try self.init(data: json)
    }
    deinit { se_deck_free(deck) }

    var count: Int { se_deck_count(deck) }

    func frame(at index: Int) -> SlideFrame? {
        guard index >= 0, index < count else { return nil }
        guard let png = StudioDeck.take(se_deck_render_png(deck, index, renderSize.width, renderSize.height)) else { return nil }
        return SlideFrame(id: index, image: png, title: stage(at: index).title)
    }

    func stage(at index: Int) -> StageInfo {
        guard let data = StudioDeck.take(se_deck_stage_json(deck, index)),
              let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return StageInfo(index: 0, count: 0, title: "")
        }
        return StageInfo(index: o["index"] as? Int ?? index, count: o["count"] as? Int ?? count,
                         title: o["title"] as? String ?? "", next: o["next"] as? String, notes: o["notes"] as? String ?? "")
    }

    private static func take(_ buf: SeBuf) -> Data? {
        guard buf.len > 0, let p = buf.ptr else { return nil }
        defer { se_buf_free(buf) }
        return Data(bytes: p, count: buf.len)
    }
    private static func lastError() -> String? { take(se_last_error()).flatMap { String(data: $0, encoding: .utf8) } }
}
