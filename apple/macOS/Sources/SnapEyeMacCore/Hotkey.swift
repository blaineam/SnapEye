import Foundation

/// An accelerator such as `Ctrl+Shift+4`; parses and prints exactly like `snapeye-core::hotkey`.
public struct Hotkey: Equatable, Hashable, Codable, CustomStringConvertible {
    public var ctrl = false, shift = false, alt = false, meta = false
    public var key: String

    public enum ParseError: Error { case invalid(String) }

    public init(_ text: String) throws {
        var key: String?
        var h = Hotkey(key: "")
        for raw in text.split(separator: "+", omittingEmptySubsequences: false) {
            let part = raw.trimmingCharacters(in: .whitespaces)
            switch part.lowercased() {
            case "ctrl", "control": h.ctrl = true
            case "shift": h.shift = true
            case "alt", "option": h.alt = true
            case "win", "super", "meta", "cmd": h.meta = true
            case "": throw ParseError.invalid(text)
            default:
                if key != nil { throw ParseError.invalid(text) }
                key = part.uppercased()
            }
        }
        guard let k = key, h.ctrl || h.alt || h.meta || k.hasPrefix("F") else { throw ParseError.invalid(text) }
        h.key = k
        self = h
    }

    private init(key: String) { self.key = key }

    public var description: String {
        var s = ""
        if ctrl { s += "Ctrl+" }
        if shift { s += "Shift+" }
        if alt { s += "Alt+" }
        if meta { s += "Super+" }
        return s + key
    }

    public init(from decoder: Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        try self.init(text)
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(description)
    }
}
