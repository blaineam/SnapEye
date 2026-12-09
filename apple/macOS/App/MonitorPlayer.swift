import Foundation
import AVFoundation
import CoreAudio
import AudioToolbox

/// A short stereo queue between the engine's thread (push) and the sound card (pull). It never grows past `limit` frames: when the
/// card falls behind, the oldest sound is dropped rather than queued, so the delay stays short. With nothing queued it gives silence.
final class MonitorRing: @unchecked Sendable {
    private let lock = NSLock()
    private var left: [Float] = []
    private var right: [Float] = []
    let limit: Int
    init(limit: Int = 4800) { self.limit = limit }       // 100 ms at 48 kHz

    func push(_ l: UnsafePointer<Float>, _ r: UnsafePointer<Float>, _ frames: Int) {
        guard frames > 0 else { return }
        lock.lock(); defer { lock.unlock() }
        left.append(contentsOf: UnsafeBufferPointer(start: l, count: frames))
        right.append(contentsOf: UnsafeBufferPointer(start: r, count: frames))
        if left.count > limit { let extra = left.count - limit; left.removeFirst(extra); right.removeFirst(extra) }
    }

    /// Fill `frames` of each side; anything not queued is silence. Never waits: if the other side holds the lock, silence.
    func pull(_ l: UnsafeMutablePointer<Float>, _ r: UnsafeMutablePointer<Float>, _ frames: Int) {
        for i in 0..<frames { l[i] = 0; r[i] = 0 }
        guard lock.try() else { return }
        defer { lock.unlock() }
        let n = min(frames, left.count)
        for i in 0..<n { l[i] = left[i]; r[i] = right[i] }
        if n > 0 { left.removeFirst(n); right.removeFirst(n) }
    }

    var queued: Int { lock.lock(); defer { lock.unlock() }; return left.count }
}

/// Plays the engine's monitor bus on the default output. The output is opened on the first sound that is not silence (so Studio
/// holds no sound device until someone monitors a channel). The delay is about a tenth of a second: for listening, not for
/// hearing yourself while you speak.
final class MonitorPlayer: @unchecked Sendable {
    let ring = MonitorRing()
    private var engine: AVAudioEngine?
    private var opening = false
    private let lock = NSLock()
    /// Where the monitor plays: a device UID from `MonitorOutputs`, or "" for the system's output.
    private(set) var outputUID = ""

    /// Move the monitor to another output. The output closes and opens again on the next sound; a device that is gone falls back to the default.
    func setOutput(_ uid: String) {
        lock.lock(); let same = uid == outputUID; outputUID = uid; lock.unlock()
        if !same { close() }
    }

    /// Called on the engine's thread: copy and return.
    func push(_ l: UnsafePointer<Float>, _ r: UnsafePointer<Float>, _ frames: Int) {
        ring.push(l, r, frames)
        guard Self.hasSound(l, r, frames) else { return }
        lock.lock(); let needed = engine == nil && !opening; if needed { opening = true }; lock.unlock()
        if needed { DispatchQueue.main.async { [weak self] in self?.open() } }
    }

    static func hasSound(_ l: UnsafePointer<Float>, _ r: UnsafePointer<Float>, _ frames: Int) -> Bool {
        for i in 0..<frames where abs(l[i]) > 0.0001 || abs(r[i]) > 0.0001 { return true }
        return false
    }

    private func open() {
        let e = AVAudioEngine()
        guard let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2) else { return }
        let ring = ring
        let node = AVAudioSourceNode(format: format) { _, _, frames, list -> OSStatus in
            let buffers = UnsafeMutableAudioBufferListPointer(list)
            guard buffers.count >= 2, let l = buffers[0].mData?.assumingMemoryBound(to: Float.self), let r = buffers[1].mData?.assumingMemoryBound(to: Float.self) else { return noErr }
            ring.pull(l, r, Int(frames))
            return noErr
        }
        e.attach(node)
        e.connect(node, to: e.mainMixerNode, format: format)
        lock.lock(); let uid = outputUID; lock.unlock()
        if !uid.isEmpty, var dev = MonitorOutputs.deviceID(forUID: uid), let unit = e.outputNode.audioUnit {
            AudioUnitSetProperty(unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &dev, UInt32(MemoryLayout<AudioDeviceID>.size))
        }
        do { try e.start() } catch { NSLog("SnapEye monitor: %@", "\(error)"); lock.lock(); opening = false; lock.unlock(); return }
        lock.lock(); engine = e; opening = false; lock.unlock()
    }

    func close() {
        lock.lock(); let e = engine; engine = nil; lock.unlock()
        e?.stop()
    }
}
