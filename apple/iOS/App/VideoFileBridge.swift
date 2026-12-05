import Foundation
import StudioHostC
import SnapEyeKit

/// Hands the engine our MP4 writer and reader (AVAssetWriter / AVAssetReader through SnapEyeKit's `MP4Writer` and
/// `MP4Reader`), so recordings and re-renders work where the engine has no video encoder of its own (iOS).
/// What the engine asked of the file reader and when, for diagnosing a clip that restarts or stalls (the tests print it on failure).
enum ReaderTrace {
    private static let lock = NSLock()
    private static var lines: [String] = []
    private static let origin = Date()
    static func note(_ text: String) {
        lock.lock(); defer { lock.unlock() }
        lines.append(String(format: "%7.3f %@", Date().timeIntervalSince(origin), text))
        if lines.count > 2000 { lines.removeFirst(500) }
    }
    private static var nextCalls = 0, windowStart = Date(), windowCount = 0, windowMax = 0.0
    /// A `next` call: logged for the first few, when slow or at the end, and as one summary line per second.
    static func noteNext(readerID: Int, ms: Double, result: String, status: String) {
        lock.lock()
        nextCalls += 1; windowCount += 1; windowMax = max(windowMax, ms)
        let interesting = nextCalls <= 30 || ms > 40 || result != "picture"
        let summary: String? = Date().timeIntervalSince(windowStart) >= 1 ? "next summary: \(windowCount) calls in the last second, slowest \(String(format: "%.0f", windowMax)) ms" : nil
        if summary != nil { windowStart = Date(); windowCount = 0; windowMax = 0 }
        lock.unlock()
        if interesting { note("reader#\(readerID) next -> \(result) in \(String(format: "%.1f", ms)) ms, \(status)") }
        if let summary { note(summary) }
    }
    static func reset() { lock.lock(); lines = []; nextCalls = 0; windowStart = Date(); windowCount = 0; windowMax = 0; lock.unlock() }
    static func dump() -> [String] { lock.lock(); defer { lock.unlock() }; return lines }
}

/// UI-test mode: pings the main thread every 250 ms from a background thread and notes every gap over a second, so a blocked
/// or starved main thread (which delays presses and state updates) shows up in the trace as itself and not as an engine stall.
enum MainThreadWatchdog {
    nonisolated(unsafe) private static var lastPong = Date()
    nonisolated(unsafe) private static var started = false
    private static let gate = NSLock()
    static func start() {
        gate.lock(); defer { gate.unlock() }
        guard !started else { return }
        started = true
        let t = Thread {
            var reported = false
            while true {
                Thread.sleep(forTimeInterval: 0.25)
                let ping = Date()
                DispatchQueue.main.async { gate.lock(); lastPong = Date(); gate.unlock() }
                Thread.sleep(forTimeInterval: 0.25)
                gate.lock(); let silent = Date().timeIntervalSince(lastPong); gate.unlock()
                if silent > 1 {
                    if !reported { ReaderTrace.note("WATCHDOG main thread silent for \(String(format: "%.1f", silent)) s (ping sent \(String(format: "%.1f", Date().timeIntervalSince(ping))) s ago), load \(ProcessInfo.processInfo.thermalState.rawValue)/\(ProcessInfo.processInfo.activeProcessorCount) cpus") }
                    reported = true
                } else if reported {
                    ReaderTrace.note("WATCHDOG main thread answering again"); reported = false
                }
            }
        }
        t.name = "snapeye.watchdog"; t.qualityOfService = .userInteractive; t.start()
    }
}

/// The file reader's work runs at the highest priority. On a loaded machine (a CI runner encoding seven files in software while it
/// plays a clip) a reader at the engine thread's priority waited seconds for its first picture and for every seek, the engine saw
/// the clip fall behind and restarted it, which made it slower still. `sync` donates the caller's wait to the reader's thread.
enum ReaderQueue {
    private static let queue = DispatchQueue(label: "snapeye.file-reader", qos: .userInteractive)
    static func run<T>(_ body: () -> T) -> T { queue.sync(execute: body) }
}

enum VideoFileBridge {
    private static var registered = false

    static func register() {
        guard !registered else { return }
        registered = true
        snapeye_studio_set_sink_callbacks(nil, { _, path, w, h, num, den in
            guard let path else { return nil }
            let fps = den == 0 ? 30 : Double(num) / Double(den)
            guard let writer = try? MP4Writer(url: URL(fileURLWithPath: String(cString: path)), width: Int(w), height: Int(h), fps: fps, audio: true) else { ReaderTrace.note("writer open FAILED \(URL(fileURLWithPath: String(cString: path)).lastPathComponent)"); return nil }
            ReaderTrace.note("writer open \(URL(fileURLWithPath: String(cString: path)).lastPathComponent) \(w)x\(h)")
            return Unmanaged.passRetained(writer).toOpaque()
        }, { _, handle, bgra, w, h, stride, pts in
            guard let handle, let bgra else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            return writer.append(bgra: bgra, width: Int(w), height: Int(h), stride: Int(stride), ptsMicros: Int64(pts)) ? 0 : -1
        }, { _, handle in
            guard let handle else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeRetainedValue()
            let started = Date()
            let n = Int64((try? writer.finish()) ?? -1)
            ReaderTrace.note("writer finish \(n) pictures in \(String(format: "%.0f", Date().timeIntervalSince(started) * 1000)) ms")
            return n
        }, { _, handle, samples, frames, channels, rate, atUs in
            guard let handle, let samples else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            return writer.appendAudio(samples: samples, frames: Int(frames), channels: Int(channels), rate: Int(rate), atMicros: Int64(atUs)) ? 0 : -1
        })
        snapeye_studio_set_reader_callbacks(nil, { _, path, w, h in
            guard let path, let w, let h,
                  let reader = ReaderQueue.run({ try? MP4Reader(url: URL(fileURLWithPath: String(cString: path))) }) else { return nil }
            w.pointee = UInt32(reader.width); h.pointee = UInt32(reader.height)
            ReaderTrace.note("reader open \(URL(fileURLWithPath: String(cString: path)).lastPathComponent)")
            return Unmanaged.passRetained(reader).toOpaque()
        }, { _, handle, rgba, capacity, pts in
            guard let handle, let rgba, let pts else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            guard Int(capacity) >= reader.width * reader.height * 4 else { return -1 }
            let started = Date()
            let t = ReaderQueue.run { reader.next(into: rgba) }
            let ms = Date().timeIntervalSince(started) * 1000
            ReaderTrace.noteNext(readerID: Int(bitPattern: handle) & 0xffff, ms: ms, result: t == nil ? "end/none" : "picture", status: reader.debugStatus)
            guard let t else { return 0 }
            pts.pointee = UInt64(max(0, t)); return 1
        }, { _, handle in
            guard let handle else { return -1 }
            ReaderTrace.note("reader rewind")
            let r = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            return ReaderQueue.run({ try? r.rewind() }) != nil ? 0 : -1
        }, { _, handle in
            if let handle { Unmanaged<MP4Reader>.fromOpaque(handle).release(); ReaderTrace.note("reader close") }
        }, { _, handle, at, frames, out in
            guard let handle, let out else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            return Int32(ReaderQueue.run { reader.readAudio(atMicros: Int64(at), frames: Int(frames), into: out) })
        })
        // Playing a video file on a cue: where to start reading and the file's facts (see studio_host.h).
        snapeye_studio_set_clip_reader_callbacks(nil, { _, handle, at in
            guard let handle else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            let started = Date()
            let ok = ReaderQueue.run { try? reader.seek(toMicros: Int64(at), accurate: true) } != nil
            ReaderTrace.note("reader seek to \(Double(at) / 1e6) s \(ok ? "ok" : "FAILED") in \(String(format: "%.0f", Date().timeIntervalSince(started) * 1000)) ms")
            return ok ? 0 : -1
        }, { _, handle, out in
            guard let handle, let out else { return -1 }
            let info = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue().clipInfo
            out.pointee = SnapEyeClipInfo(duration_us: UInt64(max(0, info.durationUs)), width: UInt32(info.width), height: UInt32(info.height),
                                          fps_num: UInt32(info.fpsNum), fps_den: UInt32(max(1, info.fpsDen)),
                                          has_audio: info.hasAudio ? 1 : 0, rotation: UInt32(info.rotation))
            return 0
        })
        // A phone camera's live H.264, decoded by VideoToolbox (see studio_host.h).
        snapeye_studio_set_live_decode_callbacks(nil, { _, _, _ in
            Unmanaged.passRetained(LiveH264Decoder()).toOpaque()
        }, { _, handle, data, len, pts in
            guard let handle, let data else { return -1 }
            let d = Unmanaged<LiveH264Decoder>.fromOpaque(handle).takeUnretainedValue()
            return d.push(Data(bytes: data, count: Int(len)), ptsUs: UInt64(pts)) ? 0 : -1
        }, { _, handle, rgba, capacity, pts in
            guard let handle, let rgba, let pts,
                  let p = Unmanaged<LiveH264Decoder>.fromOpaque(handle).takeUnretainedValue().latest(), p.rgba.count <= Int(capacity) else { return 0 }
            p.rgba.withUnsafeBytes { rgba.update(from: $0.bindMemory(to: UInt8.self).baseAddress!, count: p.rgba.count) }
            pts.pointee = p.ptsUs
            return 1
        }, { _, handle in
            if let handle { Unmanaged<LiveH264Decoder>.fromOpaque(handle).release() }
        })
        // The streaming encoder: VideoToolbox H.264 and AAC-LC (RTMP, SRT, WHIP go out without GStreamer).
        snapeye_studio_set_live_encode_callbacks(nil, { _, w, h, fps, vk, ak in
            guard let e = LiveEncoder(width: Int(w), height: Int(h), fps: Int(fps), videoKbps: Int(vk), audioKbps: Int(ak)) else { return nil }
            return Unmanaged.passRetained(e).toOpaque()
        }, { _, handle, bgra, stride, w, h, pts in
            guard let handle, let bgra else { return -1 }
            return Unmanaged<LiveEncoder>.fromOpaque(handle).takeUnretainedValue().pushVideo(bgra: bgra, stride: Int(stride), width: Int(w), height: Int(h), ptsUs: UInt64(pts)) ? 0 : -1
        }, { _, handle, samples, frames, at in
            guard let handle, let samples else { return -1 }
            return Unmanaged<LiveEncoder>.fromOpaque(handle).takeUnretainedValue().pushAudio(samples, frames: Int(frames), atUs: UInt64(at)) ? 0 : -1
        }, { _, handle, out, buf, capacity in
            guard let handle, let out, let buf else { return -1 }
            let e = Unmanaged<LiveEncoder>.fromOpaque(handle).takeUnretainedValue()
            guard let size = e.peekPacketSize() else { return 0 }
            if size > Int(capacity) { out.pointee.len = UInt(size); return -2 }
            guard let p = e.nextPacket() else { return 0 }
            p.data.withUnsafeBytes { buf.update(from: $0.bindMemory(to: UInt8.self).baseAddress!, count: p.data.count) }
            out.pointee = SnapEyeEncodedPacket(kind: p.kind.rawValue, key: p.key ? 1 : 0, pts_us: p.ptsUs, len: UInt(p.data.count))
            return 1
        }, { _, handle in
            guard let handle else { return -1 }
            Unmanaged<LiveEncoder>.fromOpaque(handle).takeUnretainedValue().finish(); return 0
        }, { _, handle in
            if let handle { Unmanaged<LiveEncoder>.fromOpaque(handle).release() }
        })
    }
}
