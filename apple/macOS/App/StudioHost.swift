import Foundation
import SnapEyeKit

/// The Studio engine (Rust, `crates/studio-host-ffi`) behind a small Swift face. Requests and replies are the JSON
/// wire format of `design/STUDIO-PROTOCOL.md`, the same the Windows and Linux app speaks.
final class StudioHost: @unchecked Sendable {
    private var handle: OpaquePointer?
    private let lock = NSLock()

    /// The monitor output, when there is one (channels then offer a Monitor switch).
    private let monitor: MonitorPlayer?

    init(recordingsDirectory: URL?, keysFile: URL?, monitor: MonitorPlayer? = nil) {
        VideoFileBridge.register()   // recordings go through AVAssetWriter, not GStreamer
        self.monitor = monitor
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

    /// What the store proved about the paid Studio plan (`StudioGrant.json`, or "null" for none). The engine refuses recording and going
    /// live only after this has been called once; dispatch can never grant a plan.
    @discardableResult
    func setEntitlement(_ grant: String) -> Bool {
        lock.lock(); defer { lock.unlock() }
        return snapeye_studio_set_entitlement(handle, grant) == 1
    }

    /// One request. Returns the reply object, or nil when the request was not valid JSON.
    /// A designed title for the editor's live preview (needs no running engine).
    func designPreview(_ request: String) -> (width: Int, height: Int, rgba: Data)? {
        var w: UInt32 = 0, h: UInt32 = 0
        var buf = [UInt8](repeating: 0, count: 1920 * 1080 * 4)
        guard snapeye_studio_design_preview(request, &w, &h, &buf, UInt(buf.count)) == 1, w > 0, h > 0 else { return nil }
        return (Int(w), Int(h), Data(buf.prefix(Int(w) * Int(h) * 4)))
    }

    /// The newest small picture of a scene or source asked for with `thumbnails_watch`, nil when there is none yet.
    func thumbnail(_ id: String) -> (width: Int, height: Int, rgba: Data)? {
        var w: UInt32 = 0, h: UInt32 = 0
        var buf = [UInt8](repeating: 0, count: 640 * 640 * 4)
        lock.lock(); defer { lock.unlock() }
        guard snapeye_studio_thumbnail(handle, id, &w, &h, &buf, UInt(buf.count)) == 1, w > 0, h > 0 else { return nil }
        return (Int(w), Int(h), Data(buf.prefix(Int(w) * Int(h) * 4)))
    }

    func dispatch(_ request: [String: Any]) -> [String: Any]? {
        guard let data = try? JSONSerialization.data(withJSONObject: request), let text = String(data: data, encoding: .utf8) else { return nil }
        return dispatch(json: text).flatMap { $0.data(using: .utf8) }.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }

    func dispatch(json: String) -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let p = snapeye_studio_dispatch(handle, json) else { return nil }
        defer { snapeye_studio_string_free(p) }
        return String(cString: p)
    }

    /// The newest program (or preview) picture as RGBA, nil until the engine has made one. The preview is only
    /// produced once it has been asked for, so the first call for it returns nil.
    func frame(preview: Bool = false) -> (width: Int, height: Int, rgba: Data)? {
        lock.lock(); defer { lock.unlock() }
        var w: UInt32 = 0, h: UInt32 = 0
        var buf = [UInt8](repeating: 0, count: 1920 * 1080 * 4)
        let r = buf.withUnsafeMutableBufferPointer { snapeye_studio_frame(handle, preview ? 1 : 0, &w, &h, $0.baseAddress, UInt($0.count)) }
        guard r == 1 else { return nil }
        return (Int(w), Int(h), Data(buf.prefix(Int(w) * Int(h) * 4)))
    }

    /// Whether the autopilot is armed and wants the microphone.
    var pilotListening: Bool { lock.lock(); defer { lock.unlock() }; return snapeye_studio_pilot_listening(handle) != 0 }

    /// Microphone samples for the autopilot.
    func pilotFeed(_ samples: [Float], rate: Int) {
        lock.lock(); defer { lock.unlock() }
        samples.withUnsafeBufferPointer { snapeye_studio_pilot_feed(handle, $0.baseAddress, UInt($0.count), UInt32(rate)) }
    }

    // MARK: Outputs

    /// How starting an output went: started, could not (a device or file problem), or refused by the Studio plan.
    enum OutputStart: Equatable {
        case started, failed, refused
        init(_ code: Int32) { self = code == 1 ? .started : code == -2 ? .refused : .failed }
    }

    /// Whether the Studio plan lets this Mac start an output it runs itself: nil when it may, else the paywall to open. The
    /// engine's own gate answers (`snapeye_studio_refusal`), the same one every press passes, so the app has no second truth.
    /// `id` and `arg` are the press that would start it: `vcam_on`/`vmic_on`/`monitor_on` with `true`, `pres_output` with
    /// `["on": true]`.
    func refusal(_ id: String, _ arg: Any) -> StudioPaywallRequest? {
        let text = (try? JSONSerialization.data(withJSONObject: arg, options: [.fragmentsAllowed])).map { String(decoding: $0, as: UTF8.self) } ?? "null"
        lock.lock(); defer { lock.unlock() }
        guard let p = snapeye_studio_refusal(handle, id, text) else { return nil }
        defer { snapeye_studio_string_free(p) }
        return StudioPaywallRequest(refusal: String(cString: p)) ?? StudioPaywallRequest(feature: "live", plan: "free")
    }

    /// Start the virtual camera: the program picture goes into the ring file the camera extension reads.
    @discardableResult func vcamStart(ringFile: URL) -> OutputStart {
        lock.lock(); defer { lock.unlock() }
        return OutputStart(snapeye_studio_vcam_start(handle, ringFile.path))
    }
    func vcamStop() { lock.lock(); defer { lock.unlock() }; snapeye_studio_vcam_stop(handle) }

    /// Run a CoreAudio call off the calling thread and give up after `seconds`: when the audio daemon is slow or
    /// stuck the call can block for minutes, and the app must stay responsive (the answer is then the fallback).
    private static func withinTime<T>(_ seconds: Double, fallback: T, _ work: @escaping @Sendable () -> T) -> T {
        let box = ResultBox<T>()
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async { box.set(work()); done.signal() }
        return done.wait(timeout: .now() + seconds) == .success ? (box.get() ?? fallback) : fallback
    }
    private final class ResultBox<T>: @unchecked Sendable {
        private var v: T?; private let l = NSLock()
        func set(_ x: T) { l.lock(); v = x; l.unlock() }
        func get() -> T? { l.lock(); defer { l.unlock() }; return v }
    }

    /// Audio output devices; a virtual cable (BlackHole, Loopback) appears here once installed. Empty if the audio
    /// system does not answer within a few seconds.
    static func micDevices(timeout: Double = 4) -> [String] {
        withinTime(timeout, fallback: []) {
            guard let p = snapeye_studio_mic_devices() else { return [] }
            defer { snapeye_studio_string_free(p) }
            return (try? JSONDecoder().decode([String].self, from: Data(String(cString: p).utf8))) ?? []
        }
    }
    /// Play the program sound into the named output device (the virtual microphone other apps listen to).
    @discardableResult func micStart(device: String, timeout: Double = 4) -> OutputStart {
        let h = SendableHandle(handle)
        return OutputStart(Self.withinTime(timeout, fallback: 0) { snapeye_studio_mic_start(h.p, device) })
    }
    private struct SendableHandle: @unchecked Sendable { let p: OpaquePointer?; init(_ p: OpaquePointer?) { self.p = p } }
    func micStop() { lock.lock(); defer { lock.unlock() }; snapeye_studio_mic_stop(handle) }

    // MARK: Pushed cameras

    /// Register a camera as a source with its own scene (the `source_add` press). False when the engine refuses.
    @discardableResult func addSource(id: String, name: String) -> Bool {
        let r = dispatch(["op": "press", "id": "source_add", "arg": ["id": id, "name": name, "kind": ["type": "phone", "peer": id]]])
        return r?["ok"] as? Bool == true
    }
    /// Register a local camera (a video input of this Mac) as a source. False when the engine refuses.
    @discardableResult func addExternalSource(id: String, name: String) -> Bool {
        dispatch(["op": "press", "id": "source_add", "arg": ["id": id, "name": name, "kind": "external"]])?["ok"] as? Bool == true
    }
    @discardableResult func removeSource(id: String) -> Bool {
        dispatch(["op": "press", "id": "source_remove", "arg": ["id": id]])?["ok"] as? Bool == true
    }
    /// Push a BGRA camera buffer (with row padding) into a registered source. True when accepted.
    /// `rotation` is clockwise degrees (0, 90, 180, 270) that stand the picture upright: the engine turns it, so capture hands
    /// the camera's orientation over instead of turning pixels itself. The user's own rotate/crop/mirror sits on top of it.
    @discardableResult func pushFrame(source id: String, width: Int, height: Int, bytesPerRow: Int, bgra: UnsafeRawPointer, opaque: Bool = true, rotation: Int = 0) -> Bool {
        lock.lock(); defer { lock.unlock() }
        if rotation != 0 {
            return snapeye_studio_source_frame_bgra_rotated(handle, id, UInt32(width), UInt32(height), UInt(bytesPerRow),
                                                            bgra.assumingMemoryBound(to: UInt8.self), opaque ? 1 : 0, UInt32(((rotation % 360) + 360) % 360)) == 1
        }
        return snapeye_studio_source_frame_bgra(handle, id, UInt32(width), UInt32(height), UInt(bytesPerRow),
                                                bgra.assumingMemoryBound(to: UInt8.self), opaque ? 1 : 0) == 1
    }

    /// Sound for a mixer input such as "mic1": mono Float at 48 kHz. True when the engine took it.
    @discardableResult func feedAudio(input: String, mono48k: [Float]) -> Bool {
        lock.lock(); defer { lock.unlock() }
        return mono48k.withUnsafeBufferPointer { snapeye_studio_feed_audio(handle, input, $0.baseAddress, UInt($0.count)) } == 1
    }
}
