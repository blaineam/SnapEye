import Foundation

/// A sound input the host can open: a microphone, an interface, a virtual cable. `channels` is how many the device offers.
public struct AudioInputDevice: Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var channels: Int
    public var available: Bool
    public init(id: String, name: String, channels: Int, available: Bool = true) {
        self.id = id; self.name = name; self.channels = channels; self.available = available
    }
}

/// Which device channels feed one mixer channel. One channel is a mono feed; two or more are summed to mono.
public struct AudioChannelBinding: Codable, Equatable, Sendable, Identifiable {
    public var mixerID: String
    public var deviceChannels: [Int]            // 0-based
    public var id: String { mixerID }
    public init(mixerID: String, deviceChannels: [Int]) { self.mixerID = mixerID; self.deviceChannels = deviceChannels }
}

public enum AudioInputState: String, Sendable { case ok, missing, denied }

/// What the shared mixer sheet needs from a host (Mac: AVCaptureSession; iOS: AVAudioSession). The host lists its devices and
/// captures the chosen one; which device channels feed which mixer channel lives in the engine (`channel_add` / `channel_input`,
/// read back from each channel's `input` and `device_state`), so the host only follows what the engine says.
@MainActor public protocol StudioAudioInputHost: AnyObject {
    var devices: [AudioInputDevice] { get }
    var selectedDeviceID: String? { get }
    var state: AudioInputState { get }
    func select(deviceID: String?)
    var onChange: (() -> Void)? { get set }
    /// The "Mic delay" trim in milliseconds (`MicDelay`), for a host whose sound reaches the engine with capture times. A host that
    /// does not offer it shows no row.
    var offersMicDelay: Bool { get }
    var micDelayMs: Int { get }
    func setMicDelay(ms: Int)
}

public extension StudioAudioInputHost {
    var offersMicDelay: Bool { false }
    var micDelayMs: Int { 0 }
    func setMicDelay(ms: Int) {}
}

/// Pure channel routing: interleaved device samples in, one mono feed per mixer channel out.
public enum AudioChannelMapper {
    public static func mix(interleaved: [Float], channels: Int, bindings: [AudioChannelBinding]) -> [String: [Float]] {
        guard channels > 0, !interleaved.isEmpty else { return [:] }
        let frames = interleaved.count / channels
        var out: [String: [Float]] = [:]
        for b in bindings {
            let picks = b.deviceChannels.filter { $0 >= 0 && $0 < channels }
            guard !picks.isEmpty else { continue }
            var mono = [Float](repeating: 0, count: frames)
            let gain = 1 / Float(picks.count)
            for f in 0..<frames {
                var sum: Float = 0
                for c in picks { sum += interleaved[f * channels + c] }
                mono[f] = sum * gain
            }
            out[b.mixerID] = mono
        }
        return out
    }

    /// Linear resample to 48 kHz for hosts whose device runs at another rate.
    public static func resampleTo48k(_ x: [Float], from rate: Double) -> [Float] {
        guard rate > 0, rate != 48_000, x.count > 1 else { return x }
        let n = Int(Double(x.count) * 48_000 / rate)
        return (0..<n).map { i in
            let p = Double(i) * rate / 48_000, k = Int(p), t = Float(p - Double(k))
            return x[k] * (1 - t) + x[min(k + 1, x.count - 1)] * t
        }
    }
}

/// Which route changes of the audio session are worth reading the inputs again and restarting the capture for. Starting the capture
/// (category, preferred input, engine start) changes the route itself and tells us so: answering that with another restart is a loop
/// that blocked the main thread for seconds at a time, so only a device that came or went (or an unknown change) counts.
public enum AudioRouteChange {
    /// `AVAudioSession.RouteChangeReason` raw values: 0 unknown, 1 new device, 2 old device gone, 3 category change, 4 override,
    /// 6 wake from sleep, 7 no suitable route, 8 route configuration change.
    public static func needsRestart(reasonRaw: UInt?) -> Bool {
        guard let r = reasonRaw else { return true }
        switch r {
        case 0, 1, 2: return true
        default: return false
        }
    }
}
