import Foundation
import VideoToolbox
import AVFoundation
import CoreMedia

// MARK: - Live H.264 in: a phone's camera over the network, decoded by VideoToolbox

/// Decodes a live Annex-B H.264 stream (a phone camera) with VideoToolbox: bytes in, the newest picture out as tightly
/// packed top-down RGBA. A new parameter set (a change of size or profile) restarts the session; pictures are decoded as
/// they arrive (no frame reordering is assumed, which is what phones and WebRTC senders produce).
public final class LiveH264Decoder: @unchecked Sendable {
    public struct Picture: Equatable, Sendable { public var width: Int, height: Int, rgba: Data, ptsUs: UInt64 }

    private let lock = NSLock()          // the stream state (bytes, parameter sets, session)
    private let outLock = NSLock()       // the newest picture: VideoToolbox may call back on the thread that is decoding, so it needs its own lock
    private var pending = Data()              // bytes not yet split into whole NAL units
    private var sps: Data?, pps: Data?
    private var format: CMVideoFormatDescription?
    private var session: VTDecompressionSession?
    private var slices: [Data] = []           // NAL units of the access unit being collected
    private var slicePts: UInt64 = 0
    private var newest: Picture?
    private var taken = true
    public var framesDecoded: Int { outLock.lock(); defer { outLock.unlock() }; return decodedCount }
    private var decodedCount = 0
    public private(set) var restarts = 0

    public init() {}
    deinit { teardown() }

    /// Add bytes of the stream with the time of the picture they belong to. Returns false on a hard error.
    @discardableResult
    public func push(_ bytes: Data, ptsUs: UInt64) -> Bool {
        lock.lock(); defer { lock.unlock() }
        pending.append(bytes)
        var ok = true
        for nal in takeCompleteNALs() { if !handle(nal, pts: ptsUs) { ok = false } }
        return ok
    }

    /// Wait until every picture handed to the decoder has come out (tests; the engine just asks for the latest).
    public func flush() {
        lock.lock()
        let nalTail = takeTailNAL()
        for nal in nalTail { _ = handle(nal, pts: slicePts) }
        _ = decodeSlices()
        let s = session
        lock.unlock()
        if let s { VTDecompressionSessionWaitForAsynchronousFrames(s) }
    }

    /// The newest picture since the last call, or nil.
    public func latest() -> Picture? {
        outLock.lock(); defer { outLock.unlock() }
        guard !taken, let p = newest else { return nil }
        taken = true
        return p
    }

    /// The newest picture whether or not it was taken (tests).
    public var current: Picture? { outLock.lock(); defer { outLock.unlock() }; return newest }

    // MARK: stream splitting

    /// NAL units (without start codes) that are certainly complete: everything before the last start code in the buffer.
    private func takeCompleteNALs() -> [Data] {
        let starts = Self.startCodes(in: pending)
        guard starts.count >= 2 else { return [] }
        var out: [Data] = []
        for i in 0..<(starts.count - 1) { out.append(Self.strip(pending, from: starts[i], to: starts[i + 1].offset)) }
        pending = pending.subdata(in: starts[starts.count - 1].offset..<pending.count)
        return out.filter { !$0.isEmpty }
    }

    private func takeTailNAL() -> [Data] {
        let starts = Self.startCodes(in: pending)
        guard let last = starts.last else { return [] }
        let nal = Self.strip(pending, from: last, to: pending.count)
        pending = Data()
        return nal.isEmpty ? [] : [nal]
    }

    private static func startCodes(in d: Data) -> [(offset: Int, length: Int)] {
        var out: [(Int, Int)] = []
        let n = d.count
        d.withUnsafeBytes { (p: UnsafeRawBufferPointer) in
            var i = 0
            while i + 2 < n {
                if p[i] == 0, p[i + 1] == 0 {
                    if p[i + 2] == 1 { out.append((i, 3)); i += 3; continue }
                    if i + 3 < n, p[i + 2] == 0, p[i + 3] == 1 { out.append((i, 4)); i += 4; continue }
                }
                i += 1
            }
        }
        return out
    }

    private static func strip(_ d: Data, from s: (offset: Int, length: Int), to end: Int) -> Data {
        var e = end
        // trailing zero bytes belong to the next start code (4-byte form) or are padding
        while e > s.offset + s.length, d[d.startIndex + e - 1] == 0 { e -= 1 }
        return d.subdata(in: (s.offset + s.length)..<e)
    }

    // MARK: access units

    private func handle(_ nal: Data, pts: UInt64) -> Bool {
        guard let first = nal.first else { return true }
        let type = Int(first & 0x1f)
        switch type {
        case 1, 5:
            // A slice that starts a new picture (first_mb_in_slice == 0: the first bit of the slice header is 1) closes the last.
            let startsPicture = nal.count > 1 && (nal[nal.startIndex + 1] & 0x80) != 0
            if startsPicture, !slices.isEmpty { _ = decodeSlices() }
            if slices.isEmpty { slicePts = pts }
            slices.append(nal)
            return true
        case 7:
            _ = decodeSlices()
            if sps != nal { sps = nal; format = nil }
            return true
        case 8:
            _ = decodeSlices()
            if pps != nal { pps = nal; format = nil }
            return true
        default:
            _ = decodeSlices()      // AUD, SEI and the rest end the picture; they carry nothing to decode
            return true
        }
    }

    @discardableResult
    private func decodeSlices() -> Bool {
        guard !slices.isEmpty else { return true }
        defer { slices.removeAll() }
        guard let sps, let pps else { return false }
        if format == nil {
            var fd: CMVideoFormatDescription?
            let ok = sps.withUnsafeBytes { s in pps.withUnsafeBytes { p -> OSStatus in
                let ptrs: [UnsafePointer<UInt8>] = [s.bindMemory(to: UInt8.self).baseAddress!, p.bindMemory(to: UInt8.self).baseAddress!]
                let sizes = [sps.count, pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(allocator: nil, parameterSetCount: 2, parameterSetPointers: ptrs, parameterSetSizes: sizes, nalUnitHeaderLength: 4, formatDescriptionOut: &fd)
            } }
            guard ok == noErr, let fd else { return false }
            format = fd
            restartSession(for: fd)
        }
        guard let session, let format else { return false }
        // AVCC: each NAL unit with a four-byte length in front.
        var avcc = Data()
        for s in slices { var len = UInt32(s.count).bigEndian; avcc.append(Data(bytes: &len, count: 4)); avcc.append(s) }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: avcc.count, blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: avcc.count, flags: 0, blockBufferOut: &block) == kCMBlockBufferNoErr, let block else { return false }
        guard avcc.withUnsafeBytes({ CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: avcc.count) }) == kCMBlockBufferNoErr else { return false }
        var timing = CMSampleTimingInfo(duration: .invalid, presentationTimeStamp: CMTime(value: Int64(slicePts), timescale: 1_000_000), decodeTimeStamp: .invalid)
        var size = avcc.count
        var sample: CMSampleBuffer?
        guard CMSampleBufferCreateReady(allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: 1, sampleTimingEntryCount: 1, sampleTimingArray: &timing, sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample) == noErr, let sample else { return false }
        let status = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [._EnableAsynchronousDecompression, ._1xRealTimePlayback], frameRefcon: nil, infoFlagsOut: nil)
        return status == noErr
    }

    private func restartSession(for fd: CMVideoFormatDescription) {
        teardown()
        restarts += 1
        let attrs: [CFString: Any] = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA,
                                      kCVPixelBufferIOSurfacePropertiesKey: [String: Any]()]
        var cb = VTDecompressionOutputCallbackRecord(decompressionOutputCallback: { refcon, _, status, _, buffer, pts, _ in
            guard status == noErr, let buffer, let refcon else { return }
            Unmanaged<LiveH264Decoder>.fromOpaque(refcon).takeUnretainedValue().deliver(buffer, pts: pts)
        }, decompressionOutputRefCon: Unmanaged.passUnretained(self).toOpaque())
        var s: VTDecompressionSession?
        let spec: [CFString: Any] = [kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: true]
        if VTDecompressionSessionCreate(allocator: nil, formatDescription: fd, decoderSpecification: spec as CFDictionary, imageBufferAttributes: attrs as CFDictionary, outputCallback: &cb, decompressionSessionOut: &s) == noErr {
            session = s
        }
    }

    private func teardown() {
        if let s = session { VTDecompressionSessionWaitForAsynchronousFrames(s); VTDecompressionSessionInvalidate(s) }
        session = nil
    }

    private func deliver(_ buffer: CVPixelBuffer, pts: CMTime) {
        CVPixelBufferLockBaseAddress(buffer, .readOnly); defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(buffer) else { return }
        let w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer), stride = CVPixelBufferGetBytesPerRow(buffer)
        var rgba = Data(count: w * h * 4)
        rgba.withUnsafeMutableBytes { (out: UnsafeMutableRawBufferPointer) in
            for y in 0..<h {
                let s = base.advanced(by: y * stride).assumingMemoryBound(to: UInt8.self)
                let d = out.baseAddress!.advanced(by: y * w * 4).assumingMemoryBound(to: UInt8.self)
                for x in 0..<w { d[x * 4] = s[x * 4 + 2]; d[x * 4 + 1] = s[x * 4 + 1]; d[x * 4 + 2] = s[x * 4]; d[x * 4 + 3] = 255 }
            }
        }
        let p = Picture(width: w, height: h, rgba: rgba, ptsUs: UInt64(max(0, pts.seconds * 1_000_000)))
        outLock.lock(); newest = p; taken = false; decodedCount += 1; outLock.unlock()
    }
}

// MARK: - Live H.264 + AAC out: VideoToolbox and AudioToolbox for streaming

/// One packet for the engine's streaming sink (see `SnapEyeEncodedPacket` in studio_host.h).
public struct EncodedPacket: Sendable {
    public enum Kind: UInt32, Sendable { case video = 1, aacFrame = 2, audioConfig = 3 }
    public var kind: Kind
    public var key: Bool
    public var ptsUs: UInt64
    public var data: Data
}

/// Encodes the program for RTMP, SRT or WHIP: H.264 (VideoToolbox, no B-frames, a keyframe at least every 2 s, parameter
/// sets before every keyframe, Annex B) and AAC-LC (stereo 48 kHz, raw frames plus the AudioSpecificConfig once).
public final class LiveEncoder: @unchecked Sendable {
    public let width: Int, height: Int
    private let lock = NSLock()
    private var session: VTCompressionSession?
    private var packets: [EncodedPacket] = []
    private var videoOrigin: UInt64?
    private var audioOrigin: UInt64?
    private var aacFramesOut: UInt64 = 0
    private var configSent = false
    private let converter: AVAudioConverter?
    private let pcmFormat: AVAudioFormat
    private var audioQueue: [Float] = []
    private let aacSamplesPerFrame = 1024

    public init?(width: Int, height: Int, fps: Int, videoKbps: Int, audioKbps: Int) {
        self.width = width & ~1; self.height = height & ~1
        guard self.width > 0, self.height > 0 else { return nil }
        pcmFormat = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: true)!
        var desc = AudioStreamBasicDescription(mSampleRate: 48_000, mFormatID: kAudioFormatMPEG4AAC, mFormatFlags: UInt32(MPEG4ObjectID.AAC_LC.rawValue),
                                               mBytesPerPacket: 0, mFramesPerPacket: 1024, mBytesPerFrame: 0, mChannelsPerFrame: 2, mBitsPerChannel: 0, mReserved: 0)
        let aacFormat = AVAudioFormat(streamDescription: &desc)!
        converter = AVAudioConverter(from: pcmFormat, to: aacFormat)
        converter?.bitRate = max(32, audioKbps) * 1000
        guard converter != nil else { return nil }
        // Hardware encoding is the default where available; the key to ask for it exists from iOS 17.4 and macOS 13.
        var spec: [CFString: Any] = [:]
        if #available(iOS 17.4, macOS 13.0, *) { spec[kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder] = true }
        var s: VTCompressionSession?
        guard VTCompressionSessionCreate(allocator: nil, width: Int32(self.width), height: Int32(self.height), codecType: kCMVideoCodecType_H264,
                                         encoderSpecification: spec as CFDictionary, imageBufferAttributes: nil, compressedDataAllocator: nil,
                                         outputCallback: nil, refcon: nil, compressionSessionOut: &s) == noErr, let s else { return nil }
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_Main_AutoLevel)
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: fps as CFNumber)
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, value: 2 as CFNumber)
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: (fps * 2) as CFNumber)
        VTSessionSetProperty(s, key: kVTCompressionPropertyKey_AverageBitRate, value: (max(100, videoKbps) * 1000) as CFNumber)
        VTCompressionSessionPrepareToEncodeFrames(s)
        session = s
    }
    deinit { if let s = session { VTCompressionSessionInvalidate(s) } }

    // MARK: video

    /// One top-down BGRA picture (`stride` bytes per row).
    @discardableResult
    public func pushVideo(bgra: UnsafePointer<UInt8>, stride: Int, width w: Int, height h: Int, ptsUs: UInt64) -> Bool {
        guard let session, w >= self.width, h >= self.height else { return false }
        var pb: CVPixelBuffer?
        guard CVPixelBufferCreate(nil, self.width, self.height, kCVPixelFormatType_32BGRA, [kCVPixelBufferIOSurfacePropertiesKey: [String: Any]()] as CFDictionary, &pb) == kCVReturnSuccess, let pb else { return false }
        CVPixelBufferLockBaseAddress(pb, [])
        if let dst = CVPixelBufferGetBaseAddress(pb) {
            let dstStride = CVPixelBufferGetBytesPerRow(pb)
            for y in 0..<self.height { memcpy(dst + y * dstStride, bgra + y * stride, self.width * 4) }
        }
        CVPixelBufferUnlockBaseAddress(pb, [])
        lock.lock(); if videoOrigin == nil { videoOrigin = ptsUs }; let rel = ptsUs &- videoOrigin!; lock.unlock()
        let pts = CMTime(value: Int64(rel), timescale: 1_000_000)
        return VTCompressionSessionEncodeFrame(session, imageBuffer: pb, presentationTimeStamp: pts, duration: .invalid, frameProperties: nil, infoFlagsOut: nil) { [weak self] status, _, sample in
            guard status == noErr, let sample, let self else { return }
            self.queueVideo(sample, ptsUs: rel)
        } == noErr
    }

    private func queueVideo(_ sample: CMSampleBuffer, ptsUs: UInt64) {
        guard let block = CMSampleBufferGetDataBuffer(sample), let fd = CMSampleBufferGetFormatDescription(sample) else { return }
        var key = true
        if let atts = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[CFString: Any]], let a = atts.first {
            key = !((a[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false)
        }
        var out = Data()
        let start = Data([0, 0, 0, 1])
        var nalHeader: Int32 = 4
        var count = 0
        CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fd, parameterSetIndex: 0, parameterSetPointerOut: nil, parameterSetSizeOut: nil, parameterSetCountOut: &count, nalUnitHeaderLengthOut: &nalHeader)
        if key {
            for i in 0..<count {
                var p: UnsafePointer<UInt8>?; var n = 0
                if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fd, parameterSetIndex: i, parameterSetPointerOut: &p, parameterSetSizeOut: &n, parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil) == noErr, let p {
                    out.append(start); out.append(p, count: n)
                }
            }
        }
        var length = 0; var ptr: UnsafeMutablePointer<CChar>?
        guard CMBlockBufferGetDataPointer(block, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &length, dataPointerOut: &ptr) == kCMBlockBufferNoErr, let base = ptr else { return }
        var i = 0
        let raw = UnsafeRawPointer(base)
        while i + Int(nalHeader) <= length {
            var n = 0
            for b in 0..<Int(nalHeader) { n = (n << 8) | Int(raw.load(fromByteOffset: i + b, as: UInt8.self)) }
            i += Int(nalHeader)
            guard n > 0, i + n <= length else { break }
            out.append(start); out.append(Data(bytes: raw + i, count: n))
            i += n
        }
        lock.lock(); packets.append(EncodedPacket(kind: .video, key: key, ptsUs: ptsUs, data: out)); lock.unlock()
    }

    // MARK: audio

    /// `frames` interleaved stereo float samples at 48 kHz starting `atUs` (the first block fixes sound's time zero).
    @discardableResult
    public func pushAudio(_ samples: UnsafePointer<Float>, frames: Int, atUs: UInt64) -> Bool {
        lock.lock()
        if audioOrigin == nil { audioOrigin = atUs }
        audioQueue.append(contentsOf: UnsafeBufferPointer(start: samples, count: frames * 2))
        lock.unlock()
        return encodeQueuedAudio(final: false)
    }

    private func encodeQueuedAudio(final: Bool) -> Bool {
        guard let converter else { return false }
        while true {
            lock.lock()
            let have = audioQueue.count / 2
            let take = have >= aacSamplesPerFrame ? aacSamplesPerFrame : (final && have > 0 ? have : 0)
            guard take > 0 else { lock.unlock(); return true }
            var chunk = Array(audioQueue.prefix(take * 2)); audioQueue.removeFirst(take * 2)
            lock.unlock()
            if take < aacSamplesPerFrame { chunk += [Float](repeating: 0, count: (aacSamplesPerFrame - take) * 2) }   // pad the last frame with silence
            guard let pcm = AVAudioPCMBuffer(pcmFormat: pcmFormat, frameCapacity: AVAudioFrameCount(aacSamplesPerFrame)) else { return false }
            pcm.frameLength = AVAudioFrameCount(aacSamplesPerFrame)
            chunk.withUnsafeBufferPointer { memcpy(pcm.floatChannelData![0], $0.baseAddress!, chunk.count * 4) }
            let comp = AVAudioCompressedBuffer(format: converter.outputFormat, packetCapacity: 4, maximumPacketSize: 2048)
            var supplied = false
            var err: NSError?
            let status = converter.convert(to: comp, error: &err) { _, st in
                if supplied { st.pointee = .noDataNow; return nil }
                supplied = true; st.pointee = .haveData; return pcm
            }
            guard status != .error, err == nil else { return false }
            lock.lock()
            if !configSent { configSent = true; packets.append(EncodedPacket(kind: .audioConfig, key: false, ptsUs: 0, data: Data([0x11, 0x90]))) }
            if let descs = comp.packetDescriptions {
                for i in 0..<Int(comp.packetCount) {
                    let d = descs[i]
                    let frame = Data(bytes: comp.data + Int(d.mStartOffset), count: Int(d.mDataByteSize))
                    let pts = aacFramesOut * UInt64(aacSamplesPerFrame) * 1_000_000 / 48_000
                    packets.append(EncodedPacket(kind: .aacFrame, key: false, ptsUs: pts, data: frame))
                    aacFramesOut += 1
                }
            }
            lock.unlock()
        }
    }

    // MARK: packets

    /// The next finished packet, or nil.
    public func nextPacket() -> EncodedPacket? {
        lock.lock(); defer { lock.unlock() }
        return packets.isEmpty ? nil : packets.removeFirst()
    }

    /// The size of the packet `nextPacket` would return, without taking it (the engine retries with a bigger buffer).
    public func peekPacketSize() -> Int? {
        lock.lock(); defer { lock.unlock() }
        return packets.first?.data.count
    }

    /// Flush the encoders; the rest comes out of `nextPacket`.
    public func finish() {
        if let s = session { VTCompressionSessionCompleteFrames(s, untilPresentationTimeStamp: .invalid) }
        _ = encodeQueuedAudio(final: true)
    }
}
