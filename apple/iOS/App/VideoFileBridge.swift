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
        let line = String(format: "%7.3f %@", Date().timeIntervalSince(origin), text)
        lines.append(line)
        mirror(line)
        if lines.count > 2000 { lines.removeFirst(500) }
    }
    /// UI-test mode: every line also goes to a file on the host (simulator processes share /tmp), so the diary survives a main thread
    /// that is too stuck to show it, and the CI job can print it after the tests whatever they did.
    private static let mirrorHandle: FileHandle? = {
        guard ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST") else { return nil }
        let path = "/tmp/snapeye-diag.log"
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        guard let h = FileHandle(forWritingAtPath: path) else { return nil }
        h.seekToEndOfFile(); h.write("---- app launch\n".data(using: .utf8)!)
        return h
    }()
    /// `-SNAPEYE_DIAG` (a build run from Xcode or devicectl on a real device): the diary goes to the console as `APPDIAG` lines.
    static let diag = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_DIAG")
    /// `-SNAPEYE_DIAG` only: the same lines in `Documents/snapeye-diag.log` of the app's container, so a run started without a console
    /// (Instruments `--launch`) can still be read afterwards (`devicectl device copy from`). Off, and never created, without the flag.
    /// Where that file is, for the engine's own diary (`SNAPEYE_DIAG_FILE`, read when the engine starts): nil without the flag.
    static var diagPath: String? {
        guard diag, let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else { return nil }
        return dir.appendingPathComponent("snapeye-diag.log").path
    }
    private static let diagFile: FileHandle? = {
        guard diag, let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else { return nil }
        let url = dir.appendingPathComponent("snapeye-diag.log")
        // Not created again when the engine (which appends its own lines to it) made it first.
        if !FileManager.default.fileExists(atPath: url.path) { FileManager.default.createFile(atPath: url.path, contents: nil) }
        let h = try? FileHandle(forWritingTo: url)
        _ = try? h?.seekToEnd()
        return h
    }()
    private static func mirror(_ line: String) {
        if let h = mirrorHandle, let d = (line + "\n").data(using: .utf8) { h.write(d) }
        if diag, let d = ("APPDIAG " + line + "\n").data(using: .utf8) {
            FileHandle.standardError.write(d)
            diagFile?.write(d)
        }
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
    private static var once = Set<String>()
    /// A line that is only worth having the first time (a call that starts: if it never returns, the diary shows it began).
    static func noteOnce(_ text: String) {
        lock.lock(); let fresh = once.insert(text).inserted; lock.unlock()
        if fresh { note(text) }
    }
    private static var audioCalls = 0
    /// Sound reads: the first few, and any slow one.
    static func noteAudio(_ phase: String, at: Int64, frames: Int, ms: Double, got: Int) {
        lock.lock(); if phase == "begin" { audioCalls += 1 }; let n = audioCalls; lock.unlock()
        if n <= 12 || ms > 100 { note("audio read \(phase) at \(Double(at) / 1e6) s, \(frames) frames" + (phase == "end" ? ", got \(got) in \(String(format: "%.1f", ms)) ms" : "")) }
    }
    static func reset() { lock.lock(); once = []; lines = []; nextCalls = 0; windowStart = Date(); windowCount = 0; windowMax = 0; lock.unlock() }
    static func dump() -> [String] { lock.lock(); defer { lock.unlock() }; return lines }
}

/// Which engine (FFI) calls are in flight right now, by thread, for the watchdog; and a note when one is made on the main thread.
enum FFIFlight {
    private static let lock = NSLock()
    private static var flying: [UInt64: (String, Date)] = [:]
    private static var mainNoted = Set<String>()
    private static var tid: UInt64 { var t: UInt64 = 0; pthread_threadid_np(nil, &t); return t }
    static func begin(_ name: String) {
        guard ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST") else { return }
        lock.lock(); flying[tid] = (name, Date())
        let first = Thread.isMainThread && mainNoted.insert(name).inserted
        lock.unlock()
        if first { ReaderTrace.note("FFI \(name) called ON THE MAIN THREAD") }
    }
    static func end() { guard ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST") else { return }; lock.lock(); flying[tid] = nil; lock.unlock() }
    static func snapshot() -> String {
        lock.lock(); defer { lock.unlock() }
        return flying.isEmpty ? "no engine call in flight" : flying.map { "tid \($0.key): \($0.value.0) for \(Int(Date().timeIntervalSince($0.value.1) * 1000)) ms" }.joined(separator: ", ")
    }
}

/// Every thread of this process with its name, state and CPU share, so a silent main thread can be told apart: waiting (blocked on
/// a lock or a call) or runnable and starved by other threads.
func threadCensus() -> String {
    var list: thread_act_array_t?
    var n: mach_msg_type_number_t = 0
    guard task_threads(mach_task_self_, &list, &n) == KERN_SUCCESS, let list else { return "(no threads)" }
    defer { vm_deallocate(mach_task_self_, vm_address_t(UInt(bitPattern: list)), vm_size_t(Int(n) * MemoryLayout<thread_t>.size)) }
    var out: [String] = []
    for i in 0..<Int(n) {
        var info = thread_basic_info()
        var count = mach_msg_type_number_t(MemoryLayout<thread_basic_info_data_t>.size / MemoryLayout<integer_t>.size)
        let ok = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { thread_info(list[i], thread_flavor_t(THREAD_BASIC_INFO), $0, &count) } }
        guard ok == KERN_SUCCESS else { continue }
        var name = [CChar](repeating: 0, count: 64)
        if let pt = pthread_from_mach_thread_np(list[i]) { pthread_getname_np(pt, &name, 64) }
        let state = ["", "run", "stop", "wait", "uninterruptible", "halted"][min(Int(info.run_state), 5)]
        let cpu = Int(info.cpu_usage) / 10
        if i == 0 || cpu >= 5 { out.append("#\(i)\(i == 0 ? "(main)" : "") \(String(cString: name)) \(state) \(cpu)%") }
    }
    return "\(n) threads: " + out.joined(separator: "; ")
}

/// The call stack of another thread of this process (the main thread, for the watchdog), innermost call first, as
/// "image symbol+offset" entries. `Thread.callStackSymbols` only knows the calling thread, so the thread is paused for a
/// moment, its registers are read and its frame records are walked, and it is resumed; the names are looked up afterwards.
/// While the thread is paused nothing here allocates memory or takes a lock (the paused thread may hold one).
func callStack(of thread: thread_t, limit: Int = 40) -> String {
#if arch(arm64)
    var pcs = [UInt](repeating: 0, count: limit)
    var n = 0
    var state = arm_thread_state64_t()
    var count = mach_msg_type_number_t(MemoryLayout<arm_thread_state64_t>.size / MemoryLayout<natural_t>.size)
    guard thread_suspend(thread) == KERN_SUCCESS else { return "(the thread could not be paused)" }
    let read = withUnsafeMutablePointer(to: &state) { $0.withMemoryRebound(to: natural_t.self, capacity: Int(count)) { thread_get_state(thread, ARM_THREAD_STATE64, $0, &count) } }
    if read == KERN_SUCCESS {
        pcs.withUnsafeMutableBufferPointer { out in
            out[0] = UInt(state.__pc); out[1] = UInt(state.__lr); n = 2
            var fp = UInt(state.__fp)
            var record: (UInt, UInt) = (0, 0)          // a frame record: the caller's frame pointer, then the return address
            while n < limit, fp != 0, fp & 7 == 0 {
                var got: vm_size_t = 0
                let ok = withUnsafeMutablePointer(to: &record) { vm_read_overwrite(mach_task_self_, vm_address_t(fp), 16, vm_address_t(UInt(bitPattern: $0)), &got) }
                guard ok == KERN_SUCCESS, got == 16, record.1 != 0 else { break }
                out[n] = record.1; n += 1
                guard record.0 > fp else { break }
                fp = record.0
            }
        }
    }
    thread_resume(thread)
    guard read == KERN_SUCCESS else { return "(the thread's registers could not be read)" }
    var lines: [String] = []
    for (i, raw) in pcs.prefix(n).enumerated() {
        let pc = raw & 0x0000_7FFF_FFFF_FFFF            // without pointer-authentication bits
        if i == 1, pc == pcs[2] & 0x0000_7FFF_FFFF_FFFF { continue }   // the link register repeats the first frame record's caller
        var info = Dl_info()
        guard dladdr(UnsafeRawPointer(bitPattern: pc), &info) != 0 else { lines.append(String(format: "0x%lx", pc)); continue }
        let image = info.dli_fname.map { URL(fileURLWithPath: String(cString: $0)).lastPathComponent } ?? "?"
        if let s = info.dli_sname { lines.append("\(image) \(String(cString: s))+\(pc - UInt(bitPattern: info.dli_saddr))") }
        else { lines.append("\(image) +\(pc - UInt(bitPattern: info.dli_fbase))") }
    }
    return lines.joined(separator: " < ")
#else
    return "(call stacks are read on arm64 only)"
#endif
}

/// A step of the Studio's start in the diary (UI-test mode only): when it was entered, when it was left, how long it took and
/// on which thread. A step that was entered and not left is named by the watchdog when the main thread goes silent, so a stall
/// at start says which call it is in. Outside UI tests this only runs the work.
enum StartStep {
    private static let on = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST") || ReaderTrace.diag
    private static let lock = NSLock()
    nonisolated(unsafe) private static var entered: [String: (Date, Bool)] = [:]
    static func run<T>(_ name: String, _ work: () throws -> T) rethrows -> T {
        guard on else { return try work() }
        let main = Thread.isMainThread, began = Date()
        let place = main ? "ON THE MAIN THREAD" : "off the main thread"
        lock.lock(); entered[name] = (began, main); lock.unlock()
        ReaderTrace.note("start step \(name): entered \(place)")
        defer {
            lock.lock(); entered[name] = nil; lock.unlock()
            ReaderTrace.note("start step \(name): left after \(Int(Date().timeIntervalSince(began) * 1000)) ms \(place)")
        }
        return try work()
    }
    /// The steps that were entered and have not been left, for the watchdog.
    static func open() -> String {
        lock.lock(); defer { lock.unlock() }
        if entered.isEmpty { return "no start step open" }
        return "open start steps: " + entered.map { "\($0.key) (\($0.value.1 ? "main thread" : "background"), \(Int(Date().timeIntervalSince($0.value.0) * 1000)) ms)" }.sorted().joined(separator: ", ")
    }
}

/// UI-test mode: pings the main thread every half second from a background thread and notes every gap over a second, so a blocked
/// or starved main thread (which delays presses and state updates) shows up in the trace as itself and not as an engine stall.
/// The report names the start step the app is in (`StartStep`), every busy thread and any engine call in flight, and is
/// followed by the main thread's call stack at that moment (what it is waiting in); while the silence lasts both are repeated
/// every 5 s, and the end of it says how long it was.
enum MainThreadWatchdog {
    nonisolated(unsafe) private static var lastPong = Date()
    nonisolated(unsafe) private static var started = false
    private static let gate = NSLock()
    /// Call this on the main thread: the watchdog remembers which thread that is, to read its call stack when it goes silent.
    static func start() {
        gate.lock(); defer { gate.unlock() }
        guard !started else { return }
        started = true
        lastPong = Date()
        let main: thread_t? = Thread.isMainThread ? mach_thread_self() : nil
        let stack: () -> String = { main.map { "WATCHDOG main thread stack: " + callStack(of: $0) } ?? "WATCHDOG main thread stack: (not known)" }
        let t = Thread {
            var reported = false, lastReport = Date(), longest = 0.0
            while true {
                Thread.sleep(forTimeInterval: 0.25)
                let ping = Date()
                DispatchQueue.main.async { gate.lock(); lastPong = Date(); gate.unlock() }
                Thread.sleep(forTimeInterval: 0.25)
                gate.lock(); let silent = Date().timeIntervalSince(lastPong); gate.unlock()
                if silent > 1 {
                    longest = max(longest, silent)
                    if !reported {
                        ReaderTrace.note("WATCHDOG main thread silent for \(String(format: "%.1f", silent)) s (ping sent \(String(format: "%.1f", Date().timeIntervalSince(ping))) s ago), \(StartStep.open()); \(threadCensus()); \(FFIFlight.snapshot())")
                        ReaderTrace.note(stack())
                        lastReport = Date()
                    } else if Date().timeIntervalSince(lastReport) >= 5 {
                        ReaderTrace.note("WATCHDOG still silent \(Int(silent)) s, \(StartStep.open()): \(threadCensus())")
                        ReaderTrace.note(stack())
                        lastReport = Date()
                    }
                    reported = true
                } else if reported {
                    ReaderTrace.note("WATCHDOG main thread answering again after \(String(format: "%.1f", longest)) s"); reported = false; longest = 0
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
    /// Opening a file: on a queue of its own (the reader's queue does not exist yet).
    private static let opening = DispatchQueue(label: "snapeye.file-open", qos: .userInteractive)
    static func run<T>(_ body: () -> T) -> T { opening.sync(execute: body) }
    /// Every other call runs on the reader's own queue, see `MP4Reader.queue`.
    static func run<T>(_ r: MP4Reader, _ body: () -> T) -> T { r.queue.sync(execute: body) }
}

enum VideoFileBridge {
    private static var registered = false
    /// Test hook: the writer reports a failure from this picture on (a disk that fills mid-recording), to prove the engine stops the
    /// recording and says why.
    nonisolated(unsafe) static var failFromPicture: Int?
    nonisolated(unsafe) fileprivate static var pictures = 0
    static func resetFailure() { failFromPicture = nil; pictures = 0 }
    static var picturesGiven: Int { pictures }

    static func register() {
        guard !registered else { return }
        registered = true
        snapeye_studio_set_sink_callbacks(nil, { _, path, w, h, num, den in
            guard let path else { return nil }
            let fps = den == 0 ? 30 : Double(num) / Double(den)
            let name = URL(fileURLWithPath: String(cString: path)).lastPathComponent
            guard let writer = try? MP4Writer(url: URL(fileURLWithPath: String(cString: path)), width: Int(w), height: Int(h), fps: fps, audio: true, tolerant: MP4WriterReasons.isTolerant(fileName: name)) else { ReaderTrace.note("writer open FAILED \(name)"); return nil }
            ReaderTrace.note("writer open \(name) \(w)x\(h)")
            let handle = Unmanaged.passRetained(writer).toOpaque()
            MP4WriterReasons.opened(writer, handle: handle)
            return handle
        }, { _, handle, bgra, w, h, stride, pts in
            guard let handle, let bgra else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            if let from = VideoFileBridge.failFromPicture { VideoFileBridge.pictures += 1; if VideoFileBridge.pictures >= from { return -1 } }
            // 0 written, 1 left out (a source's own file whose encoder is behind: the engine counts it and says so), -1 failed.
            switch writer.appendPicture(bgra: bgra, width: Int(w), height: Int(h), stride: Int(stride), ptsMicros: Int64(pts)) {
            case .written: return 0
            case .skipped: return 1
            case .failed: ReaderTrace.note("writer FAILED: \(writer.failureMessage ?? "?")"); return -1
            }
        }, { _, handle in
            guard let handle else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeRetainedValue()
            let started = Date()
            ReaderTrace.note("writer finish begin")
            var words: String?
            let n: Int64
            do { n = Int64(try writer.finish()) } catch { n = -1; words = (error as? MP4Error)?.message ?? error.localizedDescription }
            MP4WriterReasons.closed(handle: handle, words: words ?? writer.failureMessage)
            ReaderTrace.note("writer finish \(n) pictures in \(String(format: "%.0f", Date().timeIntervalSince(started) * 1000)) ms")
            return n
        }, { _, handle, samples, frames, channels, rate, atUs in
            guard let handle, let samples else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            return writer.appendAudio(samples: samples, frames: Int(frames), channels: Int(channels), rate: Int(rate), atMicros: Int64(atUs)) ? 0 : -1
        })
        snapeye_studio_set_sink_reason_callback(nil) { _, handle, buf, cap in
            guard let handle, let buf, cap > 0 else { return 0 }
            let bytes = Array(MP4WriterReasons.reason(handle: handle).utf8.prefix(Int(cap)))
            bytes.withUnsafeBufferPointer { p in if let b = p.baseAddress { memcpy(buf, b, bytes.count) } }
            return UInt(bytes.count)
        }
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
            ReaderTrace.noteOnce("reader#\(Int(bitPattern: handle) & 0xffff) next begin")
            let t = ReaderQueue.run(reader) { reader.next(into: rgba) }
            let ms = Date().timeIntervalSince(started) * 1000
            ReaderTrace.noteNext(readerID: Int(bitPattern: handle) & 0xffff, ms: ms, result: t == nil ? "end/none" : "picture", status: reader.debugStatus)
            guard let t else { return 0 }
            pts.pointee = UInt64(max(0, t)); return 1
        }, { _, handle in
            guard let handle else { return -1 }
            ReaderTrace.note("reader rewind")
            let r = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            return ReaderQueue.run(r, { try? r.rewind() }) != nil ? 0 : -1
        }, { _, handle in
            if let handle { Unmanaged<MP4Reader>.fromOpaque(handle).release(); ReaderTrace.note("reader close") }
        }, { _, handle, at, frames, out in
            guard let handle, let out else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            let started = Date()
            ReaderTrace.noteAudio("begin", at: Int64(at), frames: Int(frames), ms: 0, got: 0)
            let got = ReaderQueue.run(reader) { reader.readAudio(atMicros: Int64(at), frames: Int(frames), into: out) }
            ReaderTrace.noteAudio("end", at: Int64(at), frames: Int(frames), ms: Date().timeIntervalSince(started) * 1000, got: got)
            return Int32(got)
        })
        // Playing a video file on a cue: where to start reading and the file's facts (see studio_host.h).
        snapeye_studio_set_clip_reader_callbacks(nil, { _, handle, at in
            guard let handle else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            let started = Date()
            let ok = ReaderQueue.run(reader) { try? reader.seek(toMicros: Int64(at), accurate: true) } != nil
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
