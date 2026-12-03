import Foundation

/// File naming, ported from `snapeye-core/src/naming.rs` (golden-tested against it).
public enum Naming {
    public struct Stamp: Equatable {
        public var year, month, day, hour, minute, second: Int
        public init(year: Int, month: Int, day: Int, hour: Int, minute: Int, second: Int) {
            self.year = year; self.month = month; self.day = day
            self.hour = hour; self.minute = minute; self.second = second
        }
        public init(date: Date, calendar: Calendar = .current) {
            let c = calendar.dateComponents([.year, .month, .day, .hour, .minute, .second], from: date)
            self.init(year: c.year ?? 1970, month: c.month ?? 1, day: c.day ?? 1,
                      hour: c.hour ?? 0, minute: c.minute ?? 0, second: c.second ?? 0)
        }
    }

    /// `SnapEye 2026-12-02 at 14.03.09.png`
    public static func fileName(prefix: String, stamp s: Stamp, ext: String) -> String {
        func p(_ v: Int, _ w: Int) -> String { String(format: "%0\(w)d", v) }
        return "\(prefix) \(p(s.year, 4))-\(p(s.month, 2))-\(p(s.day, 2)) at \(p(s.hour, 2)).\(p(s.minute, 2)).\(p(s.second, 2)).\(ext)"
    }

    /// First free name in `dir`: `name`, then `stem (2).ext`, `stem (3).ext`...
    public static func uniqueURL(dir: URL, name: String, exists: (URL) -> Bool) -> URL {
        let first = dir.appendingPathComponent(name)
        if !exists(first) { return first }
        let (stem, ext) = split(name)
        var n = 2
        while true {
            let u = dir.appendingPathComponent("\(stem) (\(n))\(ext)")
            if !exists(u) { return u }
            n += 1
        }
    }

    /// `Clip.mp4` + ` trimmed` -> `Clip trimmed.mp4`, then `Clip trimmed 2.mp4`.
    public static func suffixedName(_ fileName: String, suffix: String, exists: (String) -> Bool) -> String {
        var (stem, ext) = split(fileName)
        if stem.hasSuffix(suffix) { stem.removeLast(suffix.count) }
        let first = "\(stem)\(suffix)\(ext)"
        if !exists(first) { return first }
        var n = 2
        while true {
            let c = "\(stem)\(suffix) \(n)\(ext)"
            if !exists(c) { return c }
            n += 1
        }
    }

    private static func split(_ name: String) -> (String, String) {
        guard let i = name.lastIndex(of: ".") else { return (name, "") }
        return (String(name[..<i]), String(name[i...]))
    }
}
