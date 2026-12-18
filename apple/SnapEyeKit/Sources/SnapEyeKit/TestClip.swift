import Foundation

/// A short generated video with sound, for tests of anything that plays or imports a clip (the Mac and iOS apps,
/// their UI tests): a flat colour that changes every second (red, green, blue, white,
/// cycling) and a 440 Hz tone in both channels. Written with `MP4Writer`, so it is a real H.264 + AAC .mp4.
public enum TestClip {
    /// Colours per second, as (r, g, b).
    public static let colours: [(UInt8, UInt8, UInt8)] = [(220, 40, 40), (40, 200, 60), (50, 80, 230), (240, 240, 240)]

    /// A screen recording's shape and start: tall like a phone, and its first two seconds are the near-black of SnapEye's own
    /// Capture screen (what a real recording begins on), then green, blue, white, red.
    public static let darkLead: [(UInt8, UInt8, UInt8)] = [(11, 13, 20), (11, 13, 20), (40, 200, 60), (50, 80, 230), (240, 240, 240), (220, 40, 40)]

    /// Writes `seconds` of the clip to `url` and returns it. `colours` gives one colour per second (the four above when nil).
    @discardableResult
    public static func make(seconds: Int = 3, at url: URL, width: Int = 320, height: Int = 180, fps: Int = 30, tone: Bool = true,
                            colours: [(UInt8, UInt8, UInt8)]? = nil) throws -> URL {
        let colours = (colours?.isEmpty == false ? colours : nil) ?? Self.colours
        let writer = try MP4Writer(url: url, width: width, height: height, fps: Double(fps), audio: tone)
        writer.maxWaitSteps = 6_000   // offline: wait up to 30 s for the encoder on a starved runner instead of dropping pictures
        var phase = 0.0
        let rate = 48_000, blockFrames = 960   // 20 ms
        var frame = 0
        for block in 0..<(seconds * 50) {
            if tone {
                var s = [Float](repeating: 0, count: blockFrames * 2)
                for i in 0..<blockFrames { let v = Float(0.5 * sin(phase)); phase += 2 * .pi * 440 / Double(rate); s[i * 2] = v; s[i * 2 + 1] = v }
                guard s.withUnsafeBufferPointer({ writer.appendAudio(samples: $0.baseAddress!, frames: blockFrames, channels: 2, rate: rate, atMicros: Int64(block) * 20_000) }) else { throw MP4Error(message: "The test clip's sound stopped at block \(block): \(writer.failureMessage ?? "unknown")") }
            }
            while Double(frame) / Double(fps) <= Double(block + 1) * 0.02 && frame < seconds * fps {
                let (r, g, b) = colours[(frame / fps) % colours.count]
                var px = [UInt8](repeating: 255, count: width * height * 4)
                for i in 0..<(width * height) { px[i * 4] = b; px[i * 4 + 1] = g; px[i * 4 + 2] = r }
                guard px.withUnsafeBufferPointer({ writer.append(bgra: $0.baseAddress!, width: width, height: height, stride: width * 4, ptsMicros: Int64(Double(frame) / Double(fps) * 1_000_000)) }) else { throw MP4Error(message: "The test clip's pictures stopped at picture \(frame): \(writer.failureMessage ?? "unknown")") }
                frame += 1
            }
        }
        try writer.finish()
        return url
    }
}
