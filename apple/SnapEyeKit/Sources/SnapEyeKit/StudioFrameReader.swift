import Foundation

/// Reads the newest program or preview picture into a buffer that grows to fit. A picture above 1080p (an output of 2160p, a screen
/// shown at full detail) does not fit the 1080p buffer a host starts with: the engine refuses the copy as it does when there is no
/// picture yet, and the size says which it was.
public struct StudioFrameReader {
    public typealias Copy = (_ buffer: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ width: inout UInt32, _ height: inout UInt32) -> Int32
    public typealias Size = (_ width: inout UInt32, _ height: inout UInt32) -> Int32

    public init() {}
    /// The most a picture may be (8K), so a bad size from the engine can never ask for a huge buffer.
    static let limit = 7680 * 4320 * 4

    /// `copy` is `snapeye_studio_frame`, `size` is `snapeye_studio_frame_size`; the buffer is the caller's, kept between reads.
    public func read(into buffer: inout [UInt8], copy: Copy, size: Size) -> (width: Int, height: Int, rgba: Data)? {
        var w: UInt32 = 0, h: UInt32 = 0
        var r = buffer.withUnsafeMutableBufferPointer { copy($0.baseAddress!, $0.count, &w, &h) }
        if r != 1 {
            var sw: UInt32 = 0, sh: UInt32 = 0
            guard size(&sw, &sh) == 1, sw > 0, sh > 0 else { return nil }
            let need = Int(sw) * Int(sh) * 4
            guard need > buffer.count, need <= Self.limit else { return nil }
            buffer = [UInt8](repeating: 0, count: need)
            r = buffer.withUnsafeMutableBufferPointer { copy($0.baseAddress!, $0.count, &w, &h) }
        }
        guard r == 1, w > 0, h > 0, Int(w) * Int(h) * 4 <= buffer.count else { return nil }
        return (Int(w), Int(h), Data(buffer.prefix(Int(w) * Int(h) * 4)))
    }
}
