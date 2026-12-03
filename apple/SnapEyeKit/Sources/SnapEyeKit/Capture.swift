import Foundation

/// File naming and the hand-over folder shared by the app and the ReplayKit broadcast extension.
public enum CaptureNaming {
    /// "SnapEye Recording 2026-12-02 at 4.21.33 PM.mov" (the names the other SnapEye apps use).
    public static func name(kind: String, ext: String, date: Date = Date(), calendar: Calendar = .current,
                            locale: Locale = Locale(identifier: "en_US_POSIX")) -> String {
        let f = DateFormatter()
        f.calendar = calendar; f.locale = locale; f.timeZone = calendar.timeZone
        f.dateFormat = "yyyy-MM-dd 'at' h.mm.ss a"
        return "SnapEye \(kind) \(f.string(from: date)).\(ext)"
    }
}

/// Recordings the broadcast extension finished, waiting for the app to move them into Photos.
/// The extension has about 50 MB of memory, so it only ever writes files here; the app does the rest.
public struct BroadcastInbox: Sendable {
    public static let groupID = "group.com.blainemiller.snapeye"
    public let directory: URL

    public init(directory: URL) { self.directory = directory }

    public static func shared() -> BroadcastInbox? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: groupID)
            .map { BroadcastInbox(directory: $0.appendingPathComponent("Broadcasts", isDirectory: true)) }
    }

    /// A new file for the extension to write. Ends in `.part` until `finish` renames it.
    public func newRecording(date: Date = Date()) throws -> URL {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory.appendingPathComponent(CaptureNaming.name(kind: "Recording", ext: "mov.part", date: date))
    }

    public func finish(_ part: URL) throws -> URL {
        let done = part.deletingPathExtension()   // drops ".part"
        try? FileManager.default.removeItem(at: done)
        try FileManager.default.moveItem(at: part, to: done)
        return done
    }

    /// Finished recordings, oldest first. Half-written `.part` files are not listed.
    public func pending() -> [URL] {
        let urls = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        return urls.filter { $0.pathExtension == "mov" }.sorted {
            let a = (try? $0.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let b = (try? $1.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return a < b
        }
    }

    /// Unfinished files older than a day were left by a crashed broadcast; remove them.
    public func sweepStale(now: Date = Date()) {
        let urls = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        for u in urls where u.pathExtension == "part" {
            let d = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            if now.timeIntervalSince(d) > 86_400 { try? FileManager.default.removeItem(at: u) }
        }
    }
}
