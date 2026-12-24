import Foundation
import SnapEyeKit

/// Hands the engine our MP4 writer and reader (AVAssetWriter / AVAssetReader through SnapEyeKit's `MP4Writer` and
/// `MP4Reader`), so recordings and re-renders work where the engine has no video encoder of its own (iOS).
enum VideoFileBridge {
    private static var registered = false

    static func register() {
        guard !registered else { return }
        registered = true
        snapeye_studio_set_sink_callbacks(nil, { _, path, w, h, num, den in
            guard let path else { return nil }
            let fps = den == 0 ? 30 : Double(num) / Double(den)
            let name = URL(fileURLWithPath: String(cString: path)).lastPathComponent
            guard let writer = try? MP4Writer(url: URL(fileURLWithPath: String(cString: path)), width: Int(w), height: Int(h), fps: fps, audio: true, tolerant: MP4WriterReasons.isTolerant(fileName: name)) else { return nil }
            let handle = Unmanaged.passRetained(writer).toOpaque()
            MP4WriterReasons.opened(writer, handle: handle)
            return handle
        }, { _, handle, bgra, w, h, stride, pts in
            guard let handle, let bgra else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            switch writer.appendPicture(bgra: bgra, width: Int(w), height: Int(h), stride: Int(stride), ptsMicros: Int64(pts)) {
            case .written: return 0
            case .skipped: return 1
            case .failed: return -1
            }
        }, { _, handle in
            guard let handle else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeRetainedValue()
            var words: String?
            let n: Int64
            do { n = Int64(try writer.finish()) } catch { n = -1; words = (error as? MP4Error)?.message ?? error.localizedDescription }
            MP4WriterReasons.closed(handle: handle, words: words ?? writer.failureMessage)
            return n
        }, { _, handle, samples, frames, channels, rate, at in
            guard let handle, let samples else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            return writer.appendAudio(samples: samples, frames: Int(frames), channels: Int(channels), rate: Int(rate), atMicros: Int64(at)) ? 0 : -1
        })
        snapeye_studio_set_sink_reason_callback(nil) { _, handle, buf, cap in
            guard let handle, let buf, cap > 0 else { return 0 }
            let bytes = Array(MP4WriterReasons.reason(handle: handle).utf8.prefix(Int(cap)))
            bytes.withUnsafeBufferPointer { p in if let b = p.baseAddress { memcpy(buf, b, bytes.count) } }
            return UInt(bytes.count)
        }
        snapeye_studio_set_reader_callbacks(nil, { _, path, w, h in
            guard let path, let w, let h,
                  let reader = try? MP4Reader(url: URL(fileURLWithPath: String(cString: path))) else { return nil }
            w.pointee = UInt32(reader.width); h.pointee = UInt32(reader.height)
            return Unmanaged.passRetained(reader).toOpaque()
        }, { _, handle, rgba, capacity, pts in
            guard let handle, let rgba, let pts else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            guard Int(capacity) >= reader.width * reader.height * 4 else { return -1 }
            guard let t = reader.next(into: rgba) else { return reader.failure != nil ? -1 : 0 }   // an AVAssetReader failure is an error, not the end
            pts.pointee = UInt64(max(0, t)); return 1
        }, { _, handle in
            guard let handle else { return -1 }
            return (try? Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue().rewind()) != nil ? 0 : -1
        }, { _, handle in
            if let handle { Unmanaged<MP4Reader>.fromOpaque(handle).release() }
        }, { _, handle, at, frames, out in
            guard let handle, let out else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            return Int32(reader.readAudio(atMicros: Int64(at), frames: Int(frames), into: out))
        })
        // Playing a video file on a cue: where to start reading and the file's facts (see studio_host.h).
        snapeye_studio_set_clip_reader_callbacks(nil, { _, handle, at in
            guard let handle else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            return (try? reader.seek(toMicros: Int64(at), accurate: true)) != nil ? 0 : -1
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
