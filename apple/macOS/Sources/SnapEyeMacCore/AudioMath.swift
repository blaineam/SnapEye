import Foundation

/// Ported from `snapeye-core::audio`; golden-tested against the Rust results.
public enum AudioMath {
    public static func softClip(_ x: Float) -> Float {
        let knee: Float = 0.9
        let a = abs(x)
        if a <= knee { return x }
        let sign: Float = x < 0 ? -1 : 1
        return sign * (knee + (1 - knee) * tanhf((a - knee) / (1 - knee)))
    }

    public static func mix(_ a: [Float], _ b: [Float]) -> [Float] {
        (0..<max(a.count, b.count)).map { i in
            softClip((i < a.count ? a[i] : 0) + (i < b.count ? b[i] : 0))
        }
    }

    /// Little-endian signed 16-bit PCM.
    public static func toPCM16(_ samples: [Float]) -> [UInt8] {
        var out = [UInt8](); out.reserveCapacity(samples.count * 2)
        for s in samples {
            let v = Int16((min(max(s, -1), 1) * 32767).rounded())
            out.append(UInt8(truncatingIfNeeded: v)); out.append(UInt8(truncatingIfNeeded: v >> 8))
        }
        return out
    }
}
