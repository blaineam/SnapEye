import Foundation
import StudioHostC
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
            guard let writer = try? MP4Writer(url: URL(fileURLWithPath: String(cString: path)), width: Int(w), height: Int(h), fps: fps, audio: true) else { return nil }
            return Unmanaged.passRetained(writer).toOpaque()
        }, { _, handle, bgra, w, h, stride, pts in
            guard let handle, let bgra else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            return writer.append(bgra: bgra, width: Int(w), height: Int(h), stride: Int(stride), ptsMicros: Int64(pts)) ? 0 : -1
        }, { _, handle in
            guard let handle else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeRetainedValue()
            return Int64((try? writer.finish()) ?? -1)
        }, { _, handle, samples, frames, channels, rate, atUs in
            guard let handle, let samples else { return -1 }
            let writer = Unmanaged<MP4Writer>.fromOpaque(handle).takeUnretainedValue()
            return writer.appendAudio(samples: samples, frames: Int(frames), channels: Int(channels), rate: Int(rate), atMicros: Int64(atUs)) ? 0 : -1
        })
        snapeye_studio_set_reader_callbacks(nil, { _, path, w, h in
            guard let path, let w, let h,
                  let reader = try? MP4Reader(url: URL(fileURLWithPath: String(cString: path))) else { return nil }
            w.pointee = UInt32(reader.width); h.pointee = UInt32(reader.height)
            return Unmanaged.passRetained(reader).toOpaque()
        }, { _, handle, rgba, capacity, pts in
            guard let handle, let rgba, let pts else { return -1 }
            let reader = Unmanaged<MP4Reader>.fromOpaque(handle).takeUnretainedValue()
            guard Int(capacity) >= reader.width * reader.height * 4 else { return -1 }
            guard let t = reader.next(into: rgba) else { return 0 }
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
    }
}
