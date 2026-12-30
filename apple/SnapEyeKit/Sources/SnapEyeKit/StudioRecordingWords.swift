import Foundation

/// What the engine writes into a recording's `problems` is for a developer: file paths, error domains, codes. The person gets one plain
/// sentence first ("The back camera's own file stopped after 0.6 seconds because the phone ran out of video-encoding memory. The main
/// recording was not affected."), and the engine's own text stays one tap away under "Details".
public enum StudioRecordingWords {
    /// One problem line as the person reads it, and the technical text behind it.
    public struct Plain: Equatable, Sendable {
        public var sentence: String
        public var details: String
    }

    /// A source's id in the words people use for it.
    public static func sourceName(_ id: String) -> String {
        switch id {
        case "cam-back": return tr("back camera")
        case "cam-front": return tr("front camera")
        case "cam-tele": return tr("telephoto camera")
        case "cam-ultra": return tr("ultra wide camera")
        case "pause_card": return tr("pause card")
        case "visualizer": return tr("sound picture")
        default:
            if id.hasPrefix("picked-") { return tr("picked video") }
            return id
        }
    }

    /// The reason for a source's own file stopping, from the engine's text (`-16364` and `-11800` are AVFoundation's and the video
    /// encoder's way of saying it has no memory for another picture).
    static func isOutOfEncoderMemory(_ text: String) -> Bool {
        text.contains("-16364") || text.contains("no picture memory") || text.contains("Out of memory for a video picture")
    }

    /// The capture groups of the first match of `pattern` in `text`, or nil.
    private static func groups(_ pattern: String, _ text: String) -> [String]? {
        guard let re = try? NSRegularExpression(pattern: pattern), let m = re.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) else { return nil }
        return (1..<m.numberOfRanges).map { Range(m.range(at: $0), in: text).map { String(text[$0]) } ?? "" }
    }

    /// Turn one engine problem line into a sentence. Nothing in the sentence is a path, a domain or a code.
    public static func plain(_ problem: String) -> Plain {
        let raw = problem.trimmingCharacters(in: .whitespacesAndNewlines)
        if let g = groups(#"^([^:]+): its own file stopped at ([0-9.]+) s"#, raw) {
            let who = sourceName(g[0]), secs = g[1]
            if isOutOfEncoderMemory(raw) {
                return Plain(sentence: trf("The %@'s own file stopped after %@ seconds because the phone ran out of video-encoding memory. The main recording was not affected.", who, secs), details: raw)
            }
            if raw.contains("not keeping up") || raw.contains("took no picture") {
                return Plain(sentence: trf("The %@'s own file stopped after %@ seconds because the phone's video encoder could not keep up. The main recording was not affected.", who, secs), details: raw)
            }
            return Plain(sentence: trf("The %@'s own file stopped after %@ seconds. The main recording was not affected.", who, secs), details: raw)
        }
        if let g = groups(#"^([^:]+): ([0-9]+) pictures were left out of its own file"#, raw) {
            return Plain(sentence: trf("The %@'s own file is missing %@ pictures because the phone's video encoder was behind. The main recording was not affected.", sourceName(g[0]), g[1]), details: raw)
        }
        if let g = groups(#"the picture stalled for ([0-9.]+) s at ([0-9.]+) s"#, raw) {
            return Plain(sentence: trf("The picture froze for %@ seconds, %@ seconds in. The sound kept going.", g[0], g[1]), details: raw)
        }
        if let g = groups(#"program[^:]*: ([0-9]+) pictures? were skipped"#, raw) {
            return Plain(sentence: trf("The phone could not keep up with the picture rate you chose, so %@ pictures were skipped. The times in the file are true; the video just has fewer pictures a second.", g[0]), details: raw)
        }
        if raw.contains("not keeping up") {
            return Plain(sentence: tr("The phone could not keep up with writing the video."), details: raw)
        }
        if raw.contains("no pictures were rendered") {
            return Plain(sentence: tr("No picture was recorded."), details: raw)
        }
        if isOutOfEncoderMemory(raw) {
            return Plain(sentence: tr("The phone ran out of video-encoding memory."), details: raw)
        }
        return Plain(sentence: tr("Something went wrong while this was recording."), details: raw)
    }

    /// The plain sentences for a list of problem lines, each once.
    public static func sentences(_ problems: [String]) -> [String] {
        var seen = Set<String>(), out: [String] = []
        for p in problems { let s = plain(p).sentence; if seen.insert(s).inserted { out.append(s) } }
        return out
    }
}
