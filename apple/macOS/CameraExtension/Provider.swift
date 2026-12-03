import CoreMediaIO
import CoreVideo
import Foundation

/// Sizes offered to apps, default first (conservative 720p30, up to 1080p60).
let snapeyeModes: [(Int32, Int32, Int)] = [(1280, 720, 30), (1920, 1080, 30), (640, 360, 30), (1280, 720, 60), (1920, 1080, 60)]

/// The ring file lives in the app group container, which the sandboxed app and this sandboxed
/// extension both reach. The group id comes from Info.plist (TeamIdentifierPrefix + bundle id).
func snapeyeRingPath() -> String? {
    guard let group = Bundle.main.object(forInfoDictionaryKey: "SnapEyeAppGroup") as? String,
          let url = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
    else { return nil }
    return url.appendingPathComponent("vcam/snapeye-vcam-camera.ring").path
}

final class SnapEyeProviderSource: NSObject, CMIOExtensionProviderSource {
    private(set) var provider: CMIOExtensionProvider!
    private var deviceSource: SnapEyeDeviceSource!

    init(clientQueue: DispatchQueue?) {
        super.init()
        provider = CMIOExtensionProvider(source: self, clientQueue: clientQueue)
        deviceSource = SnapEyeDeviceSource(localizedName: "SnapEye Camera")
        do { try provider.addDevice(deviceSource.device) } catch { fatalError("Failed to add device: \(error)") }
    }

    func connect(to client: CMIOExtensionClient) throws {}
    func disconnect(from client: CMIOExtensionClient) {}
    var availableProperties: Set<CMIOExtensionProperty> { [.providerManufacturer] }
    func providerProperties(forProperties properties: Set<CMIOExtensionProperty>) throws -> CMIOExtensionProviderProperties {
        let p = CMIOExtensionProviderProperties(dictionary: [:])
        if properties.contains(.providerManufacturer) { p.manufacturer = "SnapEye" }
        return p
    }
    func setProviderProperties(_ providerProperties: CMIOExtensionProviderProperties) throws {}
}

final class SnapEyeDeviceSource: NSObject, CMIOExtensionDeviceSource {
    private(set) var device: CMIOExtensionDevice!
    private var streamSource: SnapEyeStreamSource!

    init(localizedName: String) {
        super.init()
        // A stable id so apps remember the camera across launches.
        let id = UUID(uuidString: "6E7B2D1C-5A0F-4C57-9F2E-5E4B1B6A7D32")!
        device = CMIOExtensionDevice(localizedName: localizedName, deviceID: id, legacyDeviceID: nil, source: self)
        streamSource = SnapEyeStreamSource(localizedName: "SnapEye Camera Video", device: device)
        do { try device.addStream(streamSource.stream) } catch { fatalError("Failed to add stream: \(error)") }
    }

    var availableProperties: Set<CMIOExtensionProperty> { [.deviceTransportType, .deviceModel] }
    func deviceProperties(forProperties properties: Set<CMIOExtensionProperty>) throws -> CMIOExtensionDeviceProperties {
        let p = CMIOExtensionDeviceProperties(dictionary: [:])
        if properties.contains(.deviceTransportType) { p.transportType = 0x7669_7274 } // 'virt', kIOAudioDeviceTransportTypeVirtual
        if properties.contains(.deviceModel) { p.model = "SnapEye virtual camera" }
        return p
    }
    func setDeviceProperties(_ deviceProperties: CMIOExtensionDeviceProperties) throws {}
}

final class SnapEyeStreamSource: NSObject, CMIOExtensionStreamSource {
    private(set) var stream: CMIOExtensionStream!
    private let device: CMIOExtensionDevice
    private var timer: DispatchSourceTimer?
    private let queue = DispatchQueue(label: "com.blainemiller.snapeye.camera.frames")
    private var reader: OpaquePointer?
    private var clients = 0
    private var current = snapeyeModes[0]
    let formats: [CMIOExtensionStreamFormat]

    init(localizedName: String, device: CMIOExtensionDevice) {
        self.device = device
        var made: [CMIOExtensionStreamFormat] = []
        for (w, h, fps) in snapeyeModes {
            var desc: CMVideoFormatDescription?
            CMVideoFormatDescriptionCreate(allocator: kCFAllocatorDefault, codecType: kCVPixelFormatType_32BGRA,
                                           width: w, height: h, extensions: nil, formatDescriptionOut: &desc)
            guard let d = desc else { continue }
            made.append(CMIOExtensionStreamFormat(formatDescription: d,
                                                  maxFrameDuration: CMTime(value: 1, timescale: Int32(fps)),
                                                  minFrameDuration: CMTime(value: 1, timescale: Int32(fps)),
                                                  validFrameDurations: nil))
        }
        formats = made
        super.init()
        stream = CMIOExtensionStream(localizedName: localizedName, streamID: UUID(), direction: .source,
                                     clockType: .hostTime, source: self)
        if let path = snapeyeRingPath() { reader = path.withCString { snapeye_vcam_reader_new($0) } }
    }

    var availableProperties: Set<CMIOExtensionProperty> { [.streamActiveFormatIndex, .streamFrameDuration] }
    func streamProperties(forProperties properties: Set<CMIOExtensionProperty>) throws -> CMIOExtensionStreamProperties {
        let p = CMIOExtensionStreamProperties(dictionary: [:])
        if properties.contains(.streamActiveFormatIndex) { p.activeFormatIndex = 0 }
        if properties.contains(.streamFrameDuration) { p.frameDuration = CMTime(value: 1, timescale: Int32(current.2)) }
        return p
    }
    func setStreamProperties(_ streamProperties: CMIOExtensionStreamProperties) throws {
        if let i = streamProperties.activeFormatIndex, i >= 0, i < snapeyeModes.count { current = snapeyeModes[i] }
    }
    func authorizedToStartStream(for client: CMIOExtensionClient) -> Bool { true }

    func startStream() throws {
        let t = DispatchSource.makeTimerSource(queue: queue)
        t.schedule(deadline: .now(), repeating: .nanoseconds(1_000_000_000 / current.2))
        t.setEventHandler { [weak self] in self?.emit() }
        timer = t
        t.resume()
    }
    func stopStream() throws {
        timer?.cancel()
        timer = nil
    }

    private func emit() {
        let (w, h, _) = current
        var pb: CVPixelBuffer?
        let attrs: [CFString: Any] = [kCVPixelBufferIOSurfacePropertiesKey: [:]]
        guard CVPixelBufferCreate(kCFAllocatorDefault, Int(w), Int(h), kCVPixelFormatType_32BGRA, attrs as CFDictionary, &pb) == kCVReturnSuccess,
              let buf = pb else { return }
        CVPixelBufferLockBaseAddress(buf, [])
        defer { CVPixelBufferUnlockBaseAddress(buf, []) }
        guard let base = CVPixelBufferGetBaseAddress(buf) else { return }
        let stride = CVPixelBufferGetBytesPerRow(buf)
        let tight = Int(w) * 4
        var scratch = [UInt8](repeating: 0, count: tight * Int(h))
        if let r = reader {
            _ = snapeye_vcam_reader_frame(r, UInt32(w), UInt32(h), &scratch, scratch.count)
        } else if let path = snapeyeRingPath() {
            reader = path.withCString { snapeye_vcam_reader_new($0) }
        }
        scratch.withUnsafeBytes { src in
            for y in 0..<Int(h) {
                memcpy(base + y * stride, src.baseAddress! + y * tight, tight)
            }
        }
        var fd: CMVideoFormatDescription?
        CMVideoFormatDescriptionCreateForImageBuffer(allocator: kCFAllocatorDefault, imageBuffer: buf, formatDescriptionOut: &fd)
        guard let desc = fd else { return }
        let now = CMClockGetTime(CMClockGetHostTimeClock())
        var timing = CMSampleTimingInfo(duration: CMTime(value: 1, timescale: Int32(current.2)), presentationTimeStamp: now, decodeTimeStamp: .invalid)
        var sb: CMSampleBuffer?
        CMSampleBufferCreateForImageBuffer(allocator: kCFAllocatorDefault, imageBuffer: buf, dataReady: true, makeDataReadyCallback: nil,
                                           refcon: nil, formatDescription: desc, sampleTiming: &timing, sampleBufferOut: &sb)
        if let sample = sb {
            stream.send(sample, discontinuity: [], hostTimeInNanoseconds: UInt64(now.seconds * 1_000_000_000))
        }
    }
}
