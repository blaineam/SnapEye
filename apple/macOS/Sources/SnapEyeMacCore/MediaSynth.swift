import Foundation
import AVFoundation
import CoreMedia

/// Synthetic frames and audio so the writer is tested on real files without Screen Recording.
public enum MediaSynth {
    public static func pixelBuffer(width: Int, height: Int, shade: UInt8) -> CVPixelBuffer {
        var pb: CVPixelBuffer?
        CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_32BGRA,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &pb)
        let b = pb!
        CVPixelBufferLockBaseAddress(b, [])
        let base = CVPixelBufferGetBaseAddress(b)!.assumingMemoryBound(to: UInt8.self)
        let stride = CVPixelBufferGetBytesPerRow(b)
        for y in 0..<height { for x in 0..<width {
            let p = base + y * stride + x * 4
            p[0] = shade &+ UInt8(truncatingIfNeeded: x); p[1] = UInt8(truncatingIfNeeded: y); p[2] = shade; p[3] = 255
        } }
        CVPixelBufferUnlockBaseAddress(b, [])
        return b
    }

    /// Interleaved float32 stereo sine at `start`.
    public static func audioBuffer(frames: Int, rate: Double = 48_000, start: CMTime, frequency: Double = 440, offsetFrames: Int = 0) -> CMSampleBuffer {
        var samples = [Float](repeating: 0, count: frames * 2)
        for i in 0..<frames {
            let v = Float(0.4 * sin(2 * .pi * frequency * Double(i + offsetFrames) / rate))
            samples[i * 2] = v; samples[i * 2 + 1] = v
        }
        return audioBuffer(interleaved: samples, rate: rate, start: start)
    }

    /// Interleaved float32 stereo samples as a ready sample buffer.
    public static func audioBuffer(interleaved samples: [Float], rate: Double = 48_000, start: CMTime) -> CMSampleBuffer {
        let frames = samples.count / 2
        var asbd = AudioStreamBasicDescription(mSampleRate: rate, mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked, mBytesPerPacket: 8, mFramesPerPacket: 1,
            mBytesPerFrame: 8, mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
        var fmt: CMAudioFormatDescription?
        CMAudioFormatDescriptionCreate(allocator: nil, asbd: &asbd, layoutSize: 0, layout: nil, magicCookieSize: 0, magicCookie: nil, extensions: nil, formatDescriptionOut: &fmt)
        var block: CMBlockBuffer?
        let bytes = samples.count * 4
        CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: bytes, blockAllocator: nil,
            customBlockSource: nil, offsetToData: 0, dataLength: bytes, flags: 0, blockBufferOut: &block)
        samples.withUnsafeBytes { CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block!, offsetIntoDestination: 0, dataLength: bytes) }
        var sb: CMSampleBuffer?
        CMAudioSampleBufferCreateReadyWithPacketDescriptions(allocator: nil, dataBuffer: block!, formatDescription: fmt!,
            sampleCount: frames, presentationTimeStamp: start, packetDescriptions: nil, sampleBufferOut: &sb)
        return sb!
    }
}

public struct MediaProbe: Equatable {
    public var width, height: Int
    public var duration: Double
    public var videoFrames: Int
    public var audioTracks: Int
    /// Time of the first audible sample of each audio track minus the first video frame's, in seconds (A/V offset).
    public var audioStartOffsets: [Double]
    public var codec: String

    /// Reads a file back, like the Windows `probe` tool.
    public static func read(_ url: URL) async throws -> MediaProbe {
        let asset = AVURLAsset(url: url)
        let vtracks = try await asset.loadTracks(withMediaType: .video)
        let atracks = try await asset.loadTracks(withMediaType: .audio)
        guard let v = vtracks.first else { throw CaptureError.failed("no video track") }
        let size = try await v.load(.naturalSize)
        let dur = try await asset.load(.duration).seconds
        let descs = try await v.load(.formatDescriptions)
        let sub = descs.first.map { CMFormatDescriptionGetMediaSubType($0) } ?? 0
        let codec = String(bytes: [UInt8(sub >> 24 & 255), UInt8(sub >> 16 & 255), UInt8(sub >> 8 & 255), UInt8(sub & 255)], encoding: .ascii) ?? "?"
        let reader = try AVAssetReader(asset: asset)
        let out = AVAssetReaderTrackOutput(track: v, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
        reader.add(out); reader.startReading()
        var frames = 0, firstV = Double.nan
        while let s = out.copyNextSampleBuffer() {
            if frames == 0 { firstV = CMSampleBufferGetPresentationTimeStamp(s).seconds }
            frames += 1
        }
        var offsets: [Double] = []
        for t in atracks {
            let r = try AVAssetReader(asset: asset)
            let o = AVAssetReaderTrackOutput(track: t, outputSettings: [
                AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true,
                AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48_000, AVNumberOfChannelsKey: 2])
            r.add(o); r.startReading()
            var onset = Double.nan
            while onset.isNaN, let s = o.copyNextSampleBuffer(), let block = CMSampleBufferGetDataBuffer(s) {
                var len = 0; var ptr: UnsafeMutablePointer<CChar>?
                CMBlockBufferGetDataPointer(block, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &len, dataPointerOut: &ptr)
                let f = UnsafeBufferPointer(start: UnsafeRawPointer(ptr!).assumingMemoryBound(to: Float.self), count: len / 4)
                if let i = f.firstIndex(where: { abs($0) > 0.02 }) {
                    onset = CMSampleBufferGetPresentationTimeStamp(s).seconds + Double(i / 2) / 48_000 - firstV
                }
            }
            offsets.append(onset)
        }
        return MediaProbe(width: Int(size.width), height: Int(size.height), duration: dur, videoFrames: frames,
                          audioTracks: atracks.count, audioStartOffsets: offsets, codec: codec)
    }
}
