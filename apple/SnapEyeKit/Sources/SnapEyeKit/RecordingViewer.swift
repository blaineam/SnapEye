import Foundation
import CoreGraphics

/// The arithmetic of the recording viewer (design/RECORDING-VIEWER.md, section 9): where a time sits on the filmstrip,
/// how the trim handles move, what a recording is called, which moment stands for it, how the chrome is laid out at a
/// window size, and exactly what Delete removes. No user interface types, so every rule here has a unit test.
public enum RecordingViewer {

    // MARK: Filmstrip

    /// The filmstrip keeps this much room at each end for the trim handles, in normal mode too, so nothing jumps when
    /// Trim is entered. Time 0 is at the start handle's inner edge and the end of the recording at the end handle's.
    public static let timelineInset = 16.0

    /// How many pictures the strip shows: enough to fill `width` at the recording's own shape, never fewer than 4 or more than 40.
    public static func tileCount(width: Double, height: Double, aspect: Double) -> Int {
        guard width.isFinite, height.isFinite, aspect.isFinite, width > 0, height > 0, aspect > 0 else { return 4 }
        return min(max(Int((width / (height * aspect)).rounded(.up)), 4), 40)
    }

    /// The moment each tile shows: the middle of its slot.
    public static func tileTimes(duration: Double, count: Int) -> [Double] {
        guard duration.isFinite, duration > 0, count > 0 else { return [] }
        return (0..<count).map { (Double($0) + 0.5) / Double(count) * duration }
    }

    /// Where `time` sits on a strip `width` wide. Linear between the two insets, clamped to them.
    public static func x(for time: Double, duration: Double, width: Double, inset: Double = timelineInset) -> Double {
        let lead = min(inset, max(width, 0) / 2), inner = max(width - 2 * lead, 0)
        guard duration.isFinite, duration > 0, time.isFinite else { return lead }
        return lead + min(max(time / duration, 0), 1) * inner
    }

    /// The time under `x` on a strip `width` wide. A touch in an inset is the start or the end.
    public static func time(forX x: Double, duration: Double, width: Double, inset: Double = timelineInset) -> Double {
        let lead = min(inset, max(width, 0) / 2), inner = width - 2 * lead
        guard duration.isFinite, duration > 0, inner > 0, x.isFinite else { return 0 }
        return min(max((x - lead) / inner, 0), 1) * duration
    }

    /// A tap within `radius` of a mark's tick lands exactly on that mark: the index of the nearest one, or nil.
    public static func snap(x: Double, marks: [Double], duration: Double, width: Double, radius: Double = 14, inset: Double = timelineInset) -> Int? {
        var best: (index: Int, distance: Double)?
        for (i, m) in marks.enumerated() {
            let d = abs(self.x(for: m, duration: duration, width: width, inset: inset) - x)
            if d <= radius, d < (best?.distance ?? .infinity) { best = (i, d) }
        }
        return best?.index
    }

    // MARK: Frames

    /// One frame of a recording, for the mark tolerance and for nudging a trim handle. 1/30 s when the rate is unknown.
    public static func frameDuration(nominalFrameRate rate: Double) -> Double {
        guard rate.isFinite, rate > 0 else { return 1.0 / 30 }
        return min(max(1 / rate, 1.0 / 120), 1.0 / 10)
    }

    /// `from` moved by whole frames, kept inside the recording.
    public static func step(from: Double, frames: Int, frameDuration: Double, duration: Double) -> Double {
        min(max(from + Double(frames) * frameDuration, 0), max(duration, 0))
    }

    // MARK: Trim

    public enum Handle: Sendable, Equatable { case start, end }

    /// The part of a recording a trimmed copy keeps.
    public struct Trim: Equatable, Sendable {
        /// The shortest copy that can be made.
        public static let minimum = 0.5
        public private(set) var start: Double
        public private(set) var end: Double
        public let duration: Double

        public init(duration: Double) { self.duration = max(duration.isFinite ? duration : 0, 0); start = 0; end = self.duration }

        /// The whole recording when it is shorter than the minimum.
        public var minimumLength: Double { min(Self.minimum, duration) }
        public var length: Double { end - start }
        /// True once a handle has moved in from its end.
        public var isCut: Bool { start > 0.0005 || end < duration - 0.0005 }

        /// The start handle moved to `t`. It stops the minimum short of the end handle, which never moves.
        public func movingStart(to t: Double) -> Trim { var c = self; c.start = min(max(t, 0), max(end - minimumLength, 0)); return c }
        /// The end handle moved to `t`. It stops the minimum past the start handle, which never moves.
        public func movingEnd(to t: Double) -> Trim { var c = self; c.end = max(min(t, duration), min(start + minimumLength, duration)); return c }
        public func moving(_ handle: Handle, to t: Double) -> Trim { handle == .start ? movingStart(to: t) : movingEnd(to: t) }
        /// A handle nudged by whole frames (the frame-step buttons in Trim mode: a long recording is seconds per point).
        public func nudging(_ handle: Handle, frames: Int, frameDuration: Double) -> Trim {
            moving(handle, to: time(of: handle) + Double(frames) * frameDuration)
        }
        public func time(of handle: Handle) -> Double { handle == .start ? start : end }
        /// `t` kept inside the kept part.
        public func clamp(_ t: Double) -> Double { min(max(t, start), end) }
    }

    /// Recordings under a second cannot be trimmed.
    public static func canTrim(duration: Double) -> Bool { duration.isFinite && duration >= 1.0 }

    /// What a touch on the strip takes hold of in Trim mode.
    public enum Grab: Sendable, Equatable {
        case start, end
        /// The two handles are in the same place: the direction of the drag decides (left takes the start, right the end).
        case either
        case scrub
    }

    /// Each handle answers within `reach` of its inner edge. Where both would answer, a touch left of the midpoint between
    /// the inner edges takes the start handle and one right of it the end handle; when the edges coincide the drag decides.
    public static func grab(x: Double, startX: Double, endX: Double, reach: Double = 22) -> Grab {
        let s = abs(x - startX) <= reach, e = abs(x - endX) <= reach
        if s && e {
            if endX - startX < 1 { return .either }
            return x < (startX + endX) / 2 ? .start : .end
        }
        return s ? .start : e ? .end : .scrub
    }

    /// The handle a `.either` grab becomes once the finger has moved by `dx`.
    public static func resolve(_ grab: Grab, dx: Double) -> Handle? {
        switch grab {
        case .start: return .start
        case .end: return .end
        case .either: return dx < 0 ? .start : dx > 0 ? .end : nil
        case .scrub: return nil
        }
    }

    // MARK: Marks

    /// The mark under the playhead, for the Mark toggle: the nearest one within `tolerance` (one frame).
    public static func markIndex(at time: Double, marks: [Double], within tolerance: Double) -> Int? {
        var best: (index: Int, distance: Double)?
        for (i, m) in marks.enumerated() {
            let d = abs(m - time)
            if d <= tolerance, d < (best?.distance ?? .infinity) { best = (i, d) }
        }
        return best?.index
    }

    /// `marks` with `time` added, in time order. A second mark within one frame of an existing one is not added.
    public static func addMark(_ time: Double, to marks: [Double], frameDuration: Double) -> [Double] {
        guard time.isFinite, markIndex(at: time, marks: marks, within: frameDuration) == nil else { return marks }
        return (marks + [max(time, 0)]).sorted()
    }

    public static func removeMark(at index: Int, from marks: [Double]) -> [Double] {
        guard marks.indices.contains(index) else { return marks }
        var out = marks; out.remove(at: index); return out
    }

    // MARK: Words

    /// "0:03.4", "12:05.0", and "1:02:03" from an hour up. Tenths are cut, not rounded, so the text never runs ahead of the picture.
    public static func clock(_ seconds: Double, tenths: Bool = true) -> String {
        let s = seconds.isFinite ? max(seconds, 0) : 0
        let total = Int((s * 10 + 1e-6).rounded(.down)), whole = total / 10
        if whole >= 3600 { return String(format: "%d:%02d:%02d", whole / 3600, whole % 3600 / 60, whole % 60) }
        return tenths ? String(format: "%d:%02d.%d", whole / 60, whole % 60, total % 10) : String(format: "%d:%02d", whole / 60, whole % 60)
    }

    public enum Title: Equatable, Sendable {
        case screenRecording
        case trimmedCopy
        /// A file a person named themselves: their name is shown.
        case other(String)
    }

    private static let ownPrefix = "SnapEye Recording"
    private static let trimmedSuffix = try! NSRegularExpression(pattern: #" \(trimmed( \d+)?\)$"#)

    /// What a recording is called on screen, from its file name without the extension. SnapEye's own long file names are never shown.
    public static func title(forName name: String) -> Title {
        guard name.hasPrefix(ownPrefix) else { return .other(name) }
        let all = NSRange(name.startIndex..., in: name)
        return trimmedSuffix.firstMatch(in: name, range: all) != nil ? .trimmedCopy : .screenRecording
    }

    /// The name for a new trimmed copy of `name` (both without extension): "name (trimmed)", then "(trimmed 2)", "(trimmed 3)"…
    /// A copy of a copy does not stack the word: "A (trimmed)" gives "A (trimmed 2)", as on Android. Never a name in
    /// `existing`, so an earlier copy is never replaced. Names are compared without regard to case.
    public static func trimmedName(for source: String, existing: Set<String>) -> String {
        let taken = Set(existing.map { $0.lowercased() })
        var name = source
        if let cut = trimmedSuffix.firstMatch(in: source, range: NSRange(source.startIndex..., in: source)), let r = Range(cut.range, in: source) {
            name = String(source[..<r.lowerBound])
        }
        let first = "\(name) (trimmed)"
        if !taken.contains(first.lowercased()) { return first }
        var n = 2
        while taken.contains("\(name) (trimmed \(n))".lowercased()) { n += 1 }
        return "\(name) (trimmed \(n))"
    }

    /// What the diary may say about an error: its domain and code, never its own wording (a file error's text names the file).
    public static func diaryText(for error: Error) -> String {
        let e = error as NSError
        return "\(e.domain) \(e.code)"
    }

    // MARK: The poster moment

    /// The moments tested for the poster, in order.
    public static let posterCandidates: [Double] = [0, 0.5, 1, 1.5, 2, 3]

    /// The candidates that lie inside a recording of this length (0 always does).
    public static func posterTimes(duration: Double) -> [Double] {
        posterCandidates.filter { $0 == 0 || ($0 < duration && duration.isFinite) }
    }

    /// A picture this dim (mean luma on 0...1) is taken for SnapEye's own dark screen at the start of a screen recording.
    public static func isDark(luma: Double) -> Bool { !(luma >= 0.10) }

    /// The first tested moment that is not dark; 0 when all of them are.
    public static func posterTime(duration: Double, isDark: (Double) -> Bool) -> Double {
        posterTimes(duration: duration).first { !isDark($0) } ?? 0
    }

    // MARK: What belongs to a recording, and what Delete removes

    /// The thumbnail folder's name for one state of one file: the full file name (with its extension, so "X.mov" and "X.mp4"
    /// never share pictures), its size and its modification time, so a replaced file never shows old pictures.
    public static func cacheKey(fileName: String, size: Int64, modified: Date) -> String {
        "\(fileName)-\(size)-\(Int64((modified.timeIntervalSince1970 * 1000).rounded()))"
    }

    /// Of `folders` (names in the thumbnail cache), those that belong to the file called `fileName`, whatever its size or date was.
    public static func cacheFolders(forFileName fileName: String, among folders: [String]) -> [String] {
        let prefix = fileName + "-"
        return folders.filter { f in
            guard f.hasPrefix(prefix) else { return false }
            let parts = f.dropFirst(prefix.count).split(separator: "-", omittingEmptySubsequences: false)
            return parts.count == 2 && parts.allSatisfy { !$0.isEmpty && $0.allSatisfy(\.isNumber) }
        }
    }

    /// The file name a thumbnail folder was made for, or nil when the folder is not one of ours.
    public static func fileName(ofCacheFolder folder: String) -> String? {
        let parts = folder.split(separator: "-", omittingEmptySubsequences: false)
        guard parts.count >= 3, parts.suffix(2).allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isNumber) }) else { return nil }
        return parts.dropLast(2).joined(separator: "-")
    }

    /// Where the PNG copies of a recording's marked frames are written for sharing: a folder of its own, named by the full file name.
    public static func stillsFolder(forFileName fileName: String, temporary: URL) -> URL {
        temporary.appendingPathComponent(fileName, isDirectory: true)
    }

    /// Everything Delete removes for the recording at `file`, the file itself first: the one file, its thumbnail folders in
    /// `caches` and its folder of shared stills in `temporary`. Never a trimmed copy (a recording of its own), never
    /// another recording, never anything that only begins with the same name.
    public static func deletionPlan(forFile file: URL, caches: URL, temporary: URL) -> [URL] {
        let name = file.lastPathComponent
        let folders = (try? FileManager.default.contentsOfDirectory(atPath: caches.path)) ?? []
        var plan = [file]
        plan += cacheFolders(forFileName: name, among: folders).sorted().map { caches.appendingPathComponent($0, isDirectory: true) }
        let stills = stillsFolder(forFileName: name, temporary: temporary)
        if FileManager.default.fileExists(atPath: stills.path) { plan.append(stills) }
        return plan
    }

    // MARK: Layout

    public struct Insets: Equatable, Sendable {
        public var top, leading, bottom, trailing: Double
        public init(top: Double = 0, leading: Double = 0, bottom: Double = 0, trailing: Double = 0) {
            self.top = top; self.leading = leading; self.bottom = bottom; self.trailing = trailing
        }
    }

    /// How the chrome is laid out in a window. Decided from the window's own size, never from the kind of device.
    public struct Layout: Equatable, Sendable {
        /// A window under 500 pt high (a phone on its side): two short rows instead of three, a one-line title.
        public var compact: Bool
        public var topBarHeight: Double
        /// The row with the frame steps and the time; 0 when it is folded into the transport row.
        public var timeRowHeight: Double
        public var stripHeight: Double
        public var toolbarHeight: Double
        public var panelWidth: Double
        public var panelHeight: Double
        public var stripWidth: Double
        public var toolbarWidth: Double
        /// Each toolbar button's width, in order (Delete's includes the divider and the gap before it).
        public var buttonWidths: [Double]
        /// Whether every toolbar button shows its word. All or none: a word is never cut, shrunk or shown for some buttons only.
        public var labels: Bool
        public var titleLines: Int
    }

    /// The chrome's distance from the safe area, the panel's padding and the gap between its rows.
    public static let gap = 8.0
    /// The hairline and the room that keep Delete apart from its neighbour: 8 + 1 + 8.
    public static let deleteGap = 17.0
    public static let toolbarButtons = 6
    public static let maxPanelWidth = 720.0

    /// The width one toolbar button needs to show its word whole. In a compact window the word sits beside the icon.
    public static func buttonWidth(labelWidth: Double, sideBySide: Bool) -> Double {
        sideBySide ? max(44, 18 + 6 + labelWidth + 16) : max(44, max(labelWidth, 18) + 12)
    }

    /// `labelWidths` are the measured widths of the six words in the person's language and text size.
    /// `timeWidth` is the room the time text takes in a compact window, where it shares the transport row.
    public static func layout(window: CGSize, safeArea: Insets = Insets(), labelWidths: [Double] = [], timeWidth: Double = 96) -> Layout {
        let safeWidth = max(Double(window.width) - safeArea.leading - safeArea.trailing, 0)
        let compact = Double(window.height) < 500
        let panelWidth = max(min(safeWidth - 2 * gap, maxPanelWidth), 0)
        let inner = max(panelWidth - 2 * gap, 0)
        let button = 44.0
        let strip = compact ? 44.0 : 48.0, toolbar = compact ? 44.0 : 52.0, timeRow = compact ? 0.0 : 44.0
        let rows = [timeRow, strip, toolbar].filter { $0 > 0 }
        let panelHeight = rows.reduce(0, +) + gap * Double(rows.count + 1)
        let stripWidth = compact ? inner - 3 * button - timeWidth - 4 * gap : inner - button - gap
        let n = Double(toolbarButtons)
        let wanted = labelWidths.map { buttonWidth(labelWidth: $0, sideBySide: compact) }
        let labels = labelWidths.count == toolbarButtons && wanted.reduce(0, +) + deleteGap <= inner
        // With words: each button its own width plus an equal share of what is left. Without: equal widths.
        let base = labels ? wanted : Array(repeating: button, count: toolbarButtons)
        let spare = max(inner - deleteGap - base.reduce(0, +), 0) / n
        var widths = base.map { $0 + spare }
        widths[toolbarButtons - 1] += deleteGap
        return Layout(compact: compact, topBarHeight: compact ? 44 : 52, timeRowHeight: timeRow, stripHeight: strip, toolbarHeight: toolbar,
                      panelWidth: panelWidth, panelHeight: panelHeight, stripWidth: max(stripWidth, 0), toolbarWidth: inner,
                      buttonWidths: widths, labels: labels, titleLines: compact ? 1 : 2)
    }
}

/// The recordings folder on disk: what a file looked like when a person was asked about it, and the one way a recording is removed.
public enum RecordingLibrary {
    /// A file's size and modification date, taken when the delete question opens and checked again before anything is removed:
    /// the folder is open to the system's file browser, and a different file that has taken the same name must not be deleted unasked.
    public struct Stamp: Equatable, Sendable {
        public var size: Int64
        public var modified: Date
        public init(size: Int64, modified: Date) { self.size = size; self.modified = modified }
        public static func of(_ url: URL) -> Stamp? {
            guard let a = try? FileManager.default.attributesOfItem(atPath: url.path),
                  let size = (a[.size] as? NSNumber)?.int64Value, let modified = a[.modificationDate] as? Date else { return nil }
            return Stamp(size: size, modified: modified)
        }
    }

    public enum DeleteOutcome: Equatable, Sendable {
        /// The file was removed, with its thumbnails and shared stills.
        case deleted
        /// The file was already gone (removed in the system's file browser); what was left of it was cleared.
        case alreadyGone
        /// The file is not the one the person was asked about; nothing was removed.
        case changed
        /// The system refused; nothing else was removed. The text is for the diary, never for the screen, and carries the
        /// error's domain and code only (the system's own wording names the file).
        case failed(String)
        public var succeeded: Bool { self == .deleted || self == .alreadyGone }
    }

    /// Removes the recording at `file` and what belongs to it (`RecordingViewer.deletionPlan`). The file goes through a file
    /// coordinator, which can wait for another program that holds it: call this off the main thread.
    public static func delete(file: URL, expecting stamp: Stamp?, caches: URL, temporary: URL) -> DeleteOutcome {
        let fm = FileManager.default
        let plan = RecordingViewer.deletionPlan(forFile: file, caches: caches, temporary: temporary)
        let rest = plan.dropFirst()
        guard fm.fileExists(atPath: file.path) else { rest.forEach { try? fm.removeItem(at: $0) }; return .alreadyGone }
        if let stamp, Stamp.of(file) != stamp { return .changed }
        var coordinationError: NSError?, removeError: Error?
        NSFileCoordinator(filePresenter: nil).coordinate(writingItemAt: file, options: .forDeleting, error: &coordinationError) { url in
            do { try fm.removeItem(at: url) } catch { removeError = error }
        }
        if fm.fileExists(atPath: file.path) {
            return .failed((removeError ?? coordinationError).map(RecordingViewer.diaryText(for:)) ?? "the file is still there")
        }
        rest.forEach { try? fm.removeItem(at: $0) }
        return .deleted
    }

    /// Removes thumbnail folders and shared-still folders whose recording is no longer in the library. Losing either is harmless.
    public static func sweep(caches: URL, temporary: URL, keeping fileNames: Set<String>) {
        let fm = FileManager.default
        for folder in (try? fm.contentsOfDirectory(atPath: caches.path)) ?? [] {
            if let name = RecordingViewer.fileName(ofCacheFolder: folder), !fileNames.contains(name) {
                try? fm.removeItem(at: caches.appendingPathComponent(folder))
            }
        }
        for folder in (try? fm.contentsOfDirectory(atPath: temporary.path)) ?? [] where !fileNames.contains(folder) {
            try? fm.removeItem(at: temporary.appendingPathComponent(folder))
        }
    }

    /// The files the list shows: finished `.mov` and `.mp4` files. Anything still being written has another ending and is never listed.
    public static func isListed(_ url: URL) -> Bool { ["mov", "mp4"].contains(url.pathExtension.lowercased()) }
}
