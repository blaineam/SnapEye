import Foundation

/// Reads the newest program or preview picture straight into memory of its own size, which the returned `Data` owns: one copy out of
/// the engine and no other. (It went into a buffer kept by the host and from there into a new `Data`: 37 MB a picture for a phone's
/// whole screen, twice a turn.)
public struct StudioFrameReader {
    public typealias Copy = (_ buffer: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ width: inout UInt32, _ height: inout UInt32) -> Int32
    public typealias Size = (_ width: inout UInt32, _ height: inout UInt32) -> Int32

    public init() {}
    /// The most a picture may be (8K), so a bad size from the engine can never ask for a huge buffer.
    static let limit = 7680 * 4320 * 4

    /// `copy` is `snapeye_studio_frame`, `size` is `snapeye_studio_frame_size`. Nil when there is no picture yet.
    public func read(copy: Copy, size: Size) -> (width: Int, height: Int, rgba: Data)? {
        // Twice: the picture can change to a larger size between the question and the copy, which the engine then refuses.
        for _ in 0..<2 {
            var w: UInt32 = 0, h: UInt32 = 0
            guard size(&w, &h) == 1, w > 0, h > 0 else { return nil }
            let room = Int(w) * Int(h) * 4
            guard room <= Self.limit, let memory = malloc(room) else { return nil }
            guard copy(memory.assumingMemoryBound(to: UInt8.self), room, &w, &h) == 1, w > 0, h > 0, Int(w) * Int(h) * 4 <= room else { free(memory); continue }
            return (Int(w), Int(h), Data(bytesNoCopy: memory, count: Int(w) * Int(h) * 4, deallocator: .free))
        }
        return nil
    }
}

/// How long the screen's picture pump rests between two turns.
public enum PicturePace {
    /// A turn every 1/15 s (every 1/10 s on a device that is hot), the work of the turn included: the rest used to come on top of the
    /// work, so a slow turn made the next one later still. Never less than 15 ms, so the pump cannot take a core for itself.
    public static func rest(afterMs work: Double, hot: Bool) -> Double { max(15, (hot ? 100 : 1000.0 / 15) - work) }
}

/// What a camera's pictures cost before the engine has them, counted where they arrive and read every five seconds by the diary.
public final class FrameTally: @unchecked Sendable {
    public static let cameras = FrameTally()
    /// The files' encoders: how long a writer stood waiting for one to take the next picture.
    public static let encoders = FrameTally()

    private struct Count { var taken = 0, dropped = 0, ms = 0.0, longest = 0.0, age = 0.0, size = "" }
    private let lock = NSLock()
    private var counts: [String: Count] = [:]
    public init() {}

    /// A picture arrived, `age` ms after it was captured, and was handed on in `ms`.
    public func taken(_ id: String, ms: Double, age: Double = 0, size: @autoclosure () -> String = "") {
        lock.lock(); defer { lock.unlock() }
        var c = counts[id] ?? Count()
        c.taken += 1; c.ms += ms; c.longest = max(c.longest, ms); c.age += age
        if c.size.isEmpty { c.size = size() }
        counts[id] = c
    }
    /// The system threw a picture away because the one before was still being handed on.
    public func dropped(_ id: String) { lock.lock(); counts[id, default: Count()].dropped += 1; lock.unlock() }

    /// One phrase per name since the last call, or nil when nothing came; starts again.
    public func take() -> String? {
        lock.lock(); let now = counts; counts = [:]; lock.unlock()
        guard !now.isEmpty else { return nil }
        return now.sorted { $0.key < $1.key }.map { id, c in
            let n = Double(max(1, c.taken))
            return "\(id)\(c.size.isEmpty ? "" : " " + c.size): \(c.taken) pictures, \(c.dropped) dropped, "
                + String(format: "%.0f ms old on arrival, %.1f/%.0f ms each", c.age / n, c.ms / n, c.longest)
        }.joined(separator: "; ")
    }
}
