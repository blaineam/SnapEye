import Foundation
import CoreMedia
import StudioHostC
import SnapEyeKit

/// The Studio engine (Rust, `crates/studio-host-ffi`) behind a small Swift face. Requests and replies are the JSON
/// wire format of `design/STUDIO-PROTOCOL.md`, the same the Windows and Linux app speaks.
final class StudioHost: @unchecked Sendable {
    private var handle: OpaquePointer?
    /// Serialises requests (dispatch, refusal, entitlement, thumbnails). It is NOT held across the feeds (a camera's picture, a block
    /// of sound, the autopilot's sound) or the picture reads: the engine has its own locks for those, and under one lock a holder
    /// the system had descheduled (a hot phone, three camera queues) kept the main thread's requests and the microphone waiting
    /// (design/STUDIO-HEAT.md, "One lock").
    private let lock = NSLock()
    /// The picture reads' own: they share `readBuffer`, nothing else.
    private let readLock = NSLock()

    /// The monitor output, when there is one (channels then offer a Monitor switch).
    private let monitor: MonitorPlayer?

    init(recordingsDirectory: URL?, keysFile: URL?, monitor: MonitorPlayer? = nil) {
        VideoFileBridge.register()
        self.monitor = monitor
        // `-SNAPEYE_DIAG`: the engine's own diary (slow ticks with each phase) joins the app's in the diary file.
        if let path = ReaderTrace.diagPath { setenv("SNAPEYE_DIAG_FILE", path, 1) }
        if let monitor {
            handle = snapeye_studio_new_monitored(recordingsDirectory?.path, keysFile?.path, { user, left, right, frames in
                guard let user, let left, let right else { return }
                Unmanaged<MonitorPlayer>.fromOpaque(user).takeUnretainedValue().push(left, right, Int(frames))
            }, Unmanaged.passUnretained(monitor).toOpaque())      // `monitor` is held by self until the host is freed
        } else {
            handle = snapeye_studio_new(recordingsDirectory?.path, keysFile?.path)
        }
    }
    deinit { snapeye_studio_free(handle); monitor?.close() }

    /// A designed title for the editor's live preview (needs no running engine), the engine's own drawing at up to 1920x1080.
    func designPreview(_ request: String) -> (width: Int, height: Int, rgba: Data)? {
        var w: UInt32 = 0, h: UInt32 = 0
        var buf = [UInt8](repeating: 0, count: 1920 * 1080 * 4)
        guard snapeye_studio_design_preview(request, &w, &h, &buf, UInt(buf.count)) == 1, w > 0, h > 0 else { return nil }
        return (Int(w), Int(h), Data(buf.prefix(Int(w) * Int(h) * 4)))
    }

    /// What the store proved about the paid Studio plan (`StudioGrant.json`, or "null" for none). The engine refuses recording and going
    /// live only after this has been called once, so every launch calls it, even with no plan; dispatch can never grant a plan.
    @discardableResult
    func setEntitlement(_ grant: String) -> Bool {
        lock.lock(); defer { lock.unlock() }
        return snapeye_studio_set_entitlement(handle, grant) == 1
    }

    /// Whether the Studio plan lets the app start an output it runs itself (the slide on a second screen): nil when it may, else
    /// the paywall to open. The engine's own gate answers (`snapeye_studio_refusal`), the one every press passes.
    func refusal(_ id: String, _ arg: Any) -> StudioPaywallRequest? {
        let text = (try? JSONSerialization.data(withJSONObject: arg, options: [.fragmentsAllowed])).map { String(decoding: $0, as: UTF8.self) } ?? "null"
        lock.lock(); defer { lock.unlock() }
        guard let p = snapeye_studio_refusal(handle, id, text) else { return nil }
        defer { snapeye_studio_string_free(p) }
        return StudioPaywallRequest(refusal: String(cString: p)) ?? StudioPaywallRequest(feature: "live", plan: "free")
    }

    /// The newest small picture of a scene asked for with `thumbnails_watch`, nil when there is none yet.
    func thumbnail(_ id: String) -> (width: Int, height: Int, rgba: Data)? {
        var w: UInt32 = 0, h: UInt32 = 0
        var buf = [UInt8](repeating: 0, count: 640 * 640 * 4)
        lock.lock(); defer { lock.unlock() }
        guard snapeye_studio_thumbnail(handle, id, &w, &h, &buf, UInt(buf.count)) == 1, w > 0, h > 0 else { return nil }
        return (Int(w), Int(h), Data(buf.prefix(Int(w) * Int(h) * 4)))
    }

    /// One request. Returns the reply object, or nil when the request was not valid JSON.
    func dispatch(_ request: [String: Any]) -> [String: Any]? {
        guard let data = try? JSONSerialization.data(withJSONObject: request), let text = String(data: data, encoding: .utf8) else { return nil }
        return dispatch(json: text).flatMap { $0.data(using: .utf8) }.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }

    func dispatch(json: String) -> String? {
        FFIFlight.begin("dispatch " + String(json.prefix(60))); defer { FFIFlight.end() }
        let label = String(json.prefix(90))
        let asked = Date()
        let onMain = Thread.isMainThread
        // A press that never returns must still show in the diary (a Stop that left the phase at "recording" on CI).
        let record = label.contains("\"record\"")
        if record { ReaderTrace.note("dispatch record asked, " + FFIFlight.snapshot()) }
        lock.lock(); defer { lock.unlock() }
        if record { ReaderTrace.note("dispatch record has the lock") }
        let waited = Date().timeIntervalSince(asked) * 1000
        let started = Date()
        defer {
            let took = Date().timeIntervalSince(started) * 1000
            if took > 200 || waited > 200 || label.contains("record") || label.contains("source_") || label.contains("media_") {
                ReaderTrace.note("dispatch \(label) main=\(onMain) waited \(Int(waited)) ms for the lock, engine took \(Int(took)) ms")
            }
        }
        guard let p = snapeye_studio_dispatch(handle, json) else { return nil }
        defer { snapeye_studio_string_free(p) }
        return String(cString: p)
    }

    /// Read under `readLock` only.
    private var readBuffer = [UInt8](repeating: 0, count: 1920 * 1080 * 4)

    /// The newest program (or preview) picture as RGBA, nil until the engine has made one. The preview is only
    /// produced once it has been asked for, so the first call for it returns nil.
    func frame(preview: Bool = false) -> (width: Int, height: Int, rgba: Data)? {
        FFIFlight.begin("frame"); defer { FFIFlight.end() }
        readLock.lock(); defer { readLock.unlock() }
        // One buffer for every read, under the lock: the program and the preview were each allocated and zeroed at 8 MB, ten
        // times a second, to hold a picture of under 1 MB (design/STUDIO-HEAT.md).
        // Pictures above 1080p (an output of 2160p, the screen at full detail) need more than the 1080p buffer the host starts with: it grows to fit.
        let handle = handle
        return StudioFrameReader().read(into: &readBuffer,
            copy: { snapeye_studio_frame(handle, preview ? 1 : 0, &$2, &$3, $0, UInt($1)) },
            size: { snapeye_studio_frame_size(handle, preview ? 1 : 0, &$0, &$1) })
    }

    /// Whether the autopilot is armed and wants the microphone.
    var pilotListening: Bool { snapeye_studio_pilot_listening(handle) != 0 }

    /// Microphone samples for the autopilot.
    func pilotFeed(_ samples: [Float], rate: Int) {
        samples.withUnsafeBufferPointer { snapeye_studio_pilot_feed(handle, $0.baseAddress, UInt($0.count), UInt32(rate)) }
    }

    /// A picture for a pushed source (a camera): RGBA, top row first. 1 accepted, 0 unknown source, -1 bad arguments.
    @discardableResult
    func pushFrame(source: String, width: Int, height: Int, rgba: Data) -> Int {
        FFIFlight.begin("pushFrame"); defer { FFIFlight.end() }
        return rgba.withUnsafeBytes { raw -> Int in
            guard let p = raw.bindMemory(to: UInt8.self).baseAddress else { return -1 }
            return Int(snapeye_studio_source_frame(handle, source, UInt32(width), UInt32(height), p, UInt(raw.count)))
        }
    }

    /// A camera picture (BGRA with row padding) and the quarter turn that stands it upright; the engine turns it.
    @discardableResult
    func pushFrame(source: String, frame: PictureFrame) -> Int {
        FFIFlight.begin("pushFrame"); defer { FFIFlight.end() }
        guard frame.bgra.count >= frame.bytesPerRow * frame.height else { return -1 }
        let turn = UInt32(((frame.rotation % 360) + 360) % 360)
        // How long ago the camera captured it, read now: the engine places the picture by its capture time and shows it when the
        // sound of the same moment is mixed. A picture with no believable stamp is placed on arrival, as before.
        let age = CaptureAge.micros(capturedSeconds: frame.capturedAt, nowSeconds: CMClockGetTime(CMClockGetHostTimeClock()).seconds)
        return frame.bgra.withUnsafeBytes { raw -> Int in
            guard let p = raw.bindMemory(to: UInt8.self).baseAddress else { return -1 }
            if let age {
                return Int(snapeye_studio_source_frame_bgra_rotated_at(handle, source, UInt32(frame.width), UInt32(frame.height), UInt(frame.bytesPerRow), p, 1, turn, age))
            }
            return Int(snapeye_studio_source_frame_bgra_rotated(handle, source, UInt32(frame.width), UInt32(frame.height), UInt(frame.bytesPerRow), p, 1, turn))
        }
    }

    /// Sound for a mixer input (mono, 48 kHz floats), for the recording and the autopilot. 1 accepted, 0 engine not running.
    @discardableResult
    func feedAudio(input: String, mono48k: [Float]) -> Int {
        FFIFlight.begin("feedAudio"); defer { FFIFlight.end() }
        return mono48k.withUnsafeBufferPointer { Int(snapeye_studio_feed_audio(handle, input, $0.baseAddress, UInt($0.count))) }
    }

    /// As `feedAudio`, for sound whose first sample was captured `ageMicros` before now (the hardware time of the buffer, and the
    /// input's own latency). The engine then knows when the sound waiting in the input was captured and makes the pictures wait as
    /// long as the sound takes to be mixed, so a picture and the sound made with it stay together in the recording.
    @discardableResult
    func feedAudio(input: String, mono48k: [Float], ageMicros: UInt64) -> Int {
        FFIFlight.begin("feedAudio"); defer { FFIFlight.end() }
        return mono48k.withUnsafeBufferPointer { Int(snapeye_studio_feed_audio_at(handle, input, $0.baseAddress, UInt($0.count), ageMicros)) }
    }
}
