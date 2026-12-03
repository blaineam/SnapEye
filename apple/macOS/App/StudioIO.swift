import AVFoundation
import CoreGraphics
import SnapEyeKit

/// A picture from the Studio engine (RGBA, top row first) shown on a presentation display. The engine host pushes
/// the newest program or stage picture in; the output windows pull it out through `PresentationFrameSource`.
final class EngineFrameSource: PresentationFrameSource, @unchecked Sendable {
    private let lock = NSLock()
    private var latest: [PresentationFeed: (w: Int, h: Int, rgba: Data)] = [:]

    func push(_ feed: PresentationFeed, width: Int, height: Int, rgba: Data) {
        guard width > 0, height > 0, rgba.count == width * height * 4 else { return }
        lock.lock(); latest[feed] = (width, height, rgba); lock.unlock()
    }

    func frame(for feed: PresentationFeed, pixelSize: CGSize) -> CGImage? {
        lock.lock(); let f = latest[feed]; lock.unlock()
        guard let f, let provider = CGDataProvider(data: f.rgba as CFData) else { return nil }
        return CGImage(width: f.w, height: f.h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: f.w * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

/// Microphone for the autopilot: 16 kHz mono 16-bit samples, which is what the speech follower wants, delivered in
/// chunks. Only runs while the autopilot is armed (the system asks for microphone permission on first use).
final class AutopilotMicrophone {
    private let engine = AVAudioEngine()
    private let converter: Converter
    var onSamples: (([Int16]) -> Void)?
    /// The raw microphone buffers, for a recogniser that wants audio (Apple's on-device speech).
    var onBuffer: ((AVAudioPCMBuffer) -> Void)?
    var isRunning = false

    init(rate: Double = 16_000) { converter = Converter(outputRate: rate) }

    func start() throws {
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        input.installTap(onBus: 0, bufferSize: 4096, format: format) { [weak self] buffer, _ in
            guard let self else { return }
            self.onBuffer?(buffer)
            if let out = self.converter.convert(buffer) { self.onSamples?(out) }
        }
        try engine.start()
        isRunning = true
    }
    func stop() { engine.inputNode.removeTap(onBus: 0); engine.stop(); isRunning = false }

    /// Any input format to mono Int16 at the follower's rate.
    final class Converter {
        private let outFormat: AVAudioFormat
        private var converter: AVAudioConverter?
        private var inFormat: AVAudioFormat?
        init(outputRate: Double) { outFormat = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: outputRate, channels: 1, interleaved: true)! }

        func convert(_ buffer: AVAudioPCMBuffer) -> [Int16]? {
            if inFormat != buffer.format { converter = AVAudioConverter(from: buffer.format, to: outFormat); inFormat = buffer.format }
            guard let converter else { return nil }
            let capacity = AVAudioFrameCount(Double(buffer.frameLength) * outFormat.sampleRate / buffer.format.sampleRate) + 16
            guard let out = AVAudioPCMBuffer(pcmFormat: outFormat, frameCapacity: capacity) else { return nil }
            var consumed = false
            var err: NSError?
            converter.convert(to: out, error: &err) { _, status in
                if consumed { status.pointee = .noDataNow; return nil }
                consumed = true; status.pointee = .haveData; return buffer
            }
            guard err == nil, let p = out.int16ChannelData?[0] else { return nil }
            return Array(UnsafeBufferPointer(start: p, count: Int(out.frameLength)))
        }
    }
}
