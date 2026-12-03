import Foundation

/// Captions for quick mode: cue grouping with the same readable-caption rules as `studio-captions`
/// (42 characters a line, two lines, 1 to 7 seconds on screen, a pause of 0.8 s starts a new cue) and
/// SRT/WebVTT sidecar files that match the Rust writer byte for byte (shared golden files).
public struct Cue: Equatable {
    public var id: Int
    public var startUs, endUs: Int
    public var text: String
    public var provisional = false
    public init(id: Int, startUs: Int, endUs: Int, text: String, provisional: Bool = false) {
        self.id = id; self.startUs = startUs; self.endUs = endUs; self.text = text; self.provisional = provisional
    }
}

public struct SpokenWord: Equatable {
    public var text: String
    public var startUs, endUs: Int
    public init(_ text: String, _ s: Int, _ e: Int) { self.text = text; startUs = s; endUs = e }
}

public struct CaptionRules {
    public var maxCharsPerLine = 42, maxLines = 2
    public var maxCps = 17.0
    public var minDurationUs = 1_000_000, maxDurationUs = 7_000_000, gapBreakUs = 800_000
    public init() {}
}

public enum Captions {
    /// Words into cues: break on a pause, when two lines are full, or at 7 s; keep each cue up long
    /// enough to read (reading speed and a one second minimum) without running into the next one.
    public static func cues(from words: [SpokenWord], rules r: CaptionRules = CaptionRules()) -> [Cue] {
        var out: [Cue] = []
        var cur: [SpokenWord] = []
        func text(_ w: [SpokenWord]) -> String { w.map(\.text).joined(separator: " ") }
        func flush() {
            guard let first = cur.first, let last = cur.last else { return }
            let t = text(cur)
            let readUs = Int(Double(t.count) / r.maxCps * 1_000_000)
            let end = max(last.endUs, first.startUs + max(r.minDurationUs, readUs))
            out.append(Cue(id: out.count + 1, startUs: first.startUs, endUs: min(end, first.startUs + r.maxDurationUs),
                           text: breakLines(t, max: r.maxCharsPerLine, lines: r.maxLines) ?? t))
            cur = []
        }
        for w in words {
            if let last = cur.last {
                let tooLong = text(cur + [w]).count > r.maxCharsPerLine * r.maxLines
                let pause = w.startUs - last.endUs >= r.gapBreakUs
                let tooLate = w.endUs - cur[0].startUs > r.maxDurationUs
                if tooLong || pause || tooLate { flush() }
            }
            cur.append(w)
        }
        flush()
        // A cue never overlaps the next one.
        for i in out.indices.dropLast() where out[i].endUs > out[i + 1].startUs { out[i].endUs = out[i + 1].startUs }
        return out
    }

    /// At most `lines` lines of at most `max` characters, as even as possible. nil if it cannot fit.
    public static func breakLines(_ text: String, max: Int, lines: Int) -> String? {
        let words = text.split(whereSeparator: \.isWhitespace).map(String.init)
        let total = words.reduce(0) { $0 + $1.count } + Swift.max(0, words.count - 1)
        if total <= max || lines <= 1 { return total <= max ? words.joined(separator: " ") : nil }
        guard lines == 2 else { return nil }
        var best: (Int, String)?
        for i in 1..<words.count {
            let a = words[..<i].joined(separator: " "), b = words[i...].joined(separator: " ")
            guard a.count <= max, b.count <= max else { continue }
            let longer = Swift.max(a.count, b.count)   // the split that makes the longer line shortest, like Rust
            if best == nil || longer < best!.0 { best = (longer, a + "\n" + b) }
        }
        return best?.1
    }

    // MARK: files
    private static func parts(_ us: Int) -> (Int, Int, Int, Int) { let ms = us / 1000; return (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000) }
    private static func stamp(_ us: Int, _ sep: String) -> String { let p = parts(us); return String(format: "%02d:%02d:%02d%@%03d", p.0, p.1, p.2, sep, p.3) }

    private static func body(_ text: String, vtt: Bool) -> String {
        let t = text.split(separator: "\n", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.joined(separator: "\n")
        return vtt ? t.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;") : t
    }
    private static func finals(_ cues: [Cue]) -> [Cue] {
        cues.filter { !$0.provisional && !body($0.text, vtt: false).isEmpty }.sorted { $0.startUs < $1.startUs }
    }

    public static func vtt(_ cues: [Cue]) -> String {
        "WEBVTT\n\n" + finals(cues).map { "\(stamp($0.startUs, ".")) --> \(stamp($0.endUs, "."))\n\(body($0.text, vtt: true))\n\n" }.joined()
    }
    public static func srt(_ cues: [Cue]) -> String {
        finals(cues).enumerated().map { "\($0.offset + 1)\n\(stamp($0.element.startUs, ",")) --> \(stamp($0.element.endUs, ","))\n\(body($0.element.text, vtt: false))\n\n" }.joined()
    }
    /// `clip.mp4` gets `clip.vtt` and `clip.srt` beside it.
    @discardableResult
    public static func writeSidecars(beside recording: URL, cues: [Cue]) throws -> (vtt: URL, srt: URL) {
        let v = recording.deletingPathExtension().appendingPathExtension("vtt"), s = recording.deletingPathExtension().appendingPathExtension("srt")
        try Data(vtt(cues).utf8).write(to: v, options: .atomic); try Data(srt(cues).utf8).write(to: s, options: .atomic)
        return (v, s)
    }
}
