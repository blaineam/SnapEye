import Foundation
import AVFoundation
import Accelerate
import SnapEyeKit

/// One camera picture: BGRA, top row first, with the clockwise quarter turn (0, 90, 180, 270) that stands it upright.
/// The engine does the turning, so the person's own rotate, crop and mirror in Studio sit on top of it.
struct PictureFrame: Sendable {
    var width: Int, height: Int, bytesPerRow: Int
    var bgra: Data
    var rotation: Int = 0
}

/// A picture source that pushes frames to a handler: a real camera, or a generated picture
/// in tests and in the simulator, which has no camera.
protocol PictureSource: AnyObject {
    func start(_ handler: @escaping @Sendable (PictureFrame) -> Void) throws
    func stop()
}

struct CameraChoice: Identifiable, Equatable, @unchecked Sendable {   // names and system constants only: found off the main thread, used on it
    var id: String          // the engine's source id, e.g. "cam-front"
    var name: String
    var position: AVCaptureDevice.Position
    var deviceType: AVCaptureDevice.DeviceType?
    /// A camera that is not one of the phone's own (a USB camera or capture card on an iPad): found by this id.
    var deviceID: String? = nil
}

enum CameraCatalog {
    /// On a Mac running this app every video input is a camera by its own name: built-in, USB, capture cards, virtual
    /// cameras, an iPhone through Continuity Camera. ("Front" and "Back" mean nothing on a Mac.)
    static func macDevices() -> [AVCaptureDevice] {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.builtInWideAngleCamera, .external, .continuityCamera],
                                         mediaType: .video, position: .unspecified).devices
    }
    /// The Studio's list from what the system found: each once, by name.
    static func macInputs(found: [(id: String, name: String)]) -> [CameraChoice] {
        var seen = Set<String>()
        return found.filter { seen.insert($0.id).inserted }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
            .map { CameraChoice(id: "cam-" + String($0.id.unicodeScalars.map { $0.properties.isAlphabetic || ("0"..."9").contains($0) ? Character($0) : "-" }),
                                name: $0.name, position: .unspecified, deviceType: .external, deviceID: $0.id) }
    }

    /// The cameras this device has: front, back wide, ultra-wide, telephoto.
    static func available() -> [CameraChoice] {
        if ProcessInfo.processInfo.isiOSAppOnMac { return macInputs(found: macDevices().map { ($0.uniqueID, $0.localizedName) }) }
        let types: [(AVCaptureDevice.DeviceType, AVCaptureDevice.Position, String, String)] = [
            (.builtInWideAngleCamera, .front, "cam-front", tr("Front camera")),
            (.builtInWideAngleCamera, .back, "cam-back", tr("Back camera")),
            (.builtInUltraWideCamera, .back, "cam-ultrawide", tr("Ultra-wide camera")),
            (.builtInTelephotoCamera, .back, "cam-tele", tr("Telephoto camera")),
        ]
        let own = types.compactMap { t, p, id, name in
            AVCaptureDevice.default(t, for: .video, position: p) == nil ? nil : CameraChoice(id: id, name: name, position: p, deviceType: t)
        }
        // Cameras plugged in (USB cameras and capture cards on an iPad), named as the system names them.
        let plugged = AVCaptureDevice.DiscoverySession(deviceTypes: [.external], mediaType: .video, position: .unspecified).devices.map {
            CameraChoice(id: "cam-ext-" + String($0.uniqueID.filter { $0.isLetter || $0.isNumber }.prefix(40)), name: $0.localizedName,
                         position: .unspecified, deviceType: .external, deviceID: $0.uniqueID)
        }
        return own + plugged
    }
}

/// A real camera through AVCaptureSession.
final class CaptureCameraSource: NSObject, PictureSource, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    private let choice: CameraChoice
    private let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "snapeye.camera")
    private var handler: (@Sendable (PictureFrame) -> Void)?
    private var coordinator: AVCaptureDevice.RotationCoordinator?
    init(_ choice: CameraChoice) { self.choice = choice }

    func start(_ handler: @escaping @Sendable (PictureFrame) -> Void) throws {
        guard let type = choice.deviceType,
              let device = choice.deviceID.flatMap({ AVCaptureDevice(uniqueID: $0) }) ?? AVCaptureDevice.default(type, for: .video, position: choice.position) else {
            throw NSError(domain: "snapeye", code: 2, userInfo: [NSLocalizedDescriptionKey: tr("That camera is not available.")])
        }
        self.handler = handler
        session.beginConfiguration()
        session.sessionPreset = .hd1280x720
        session.addInput(try AVCaptureDeviceInput(device: device))
        let out = AVCaptureVideoDataOutput()
        out.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
        out.alwaysDiscardsLateVideoFrames = true
        out.setSampleBufferDelegate(self, queue: queue)
        session.addOutput(out)
        session.commitConfiguration()
        // Upright pictures however the phone is held: the sensor is landscape, so a portrait phone's picture arrives on its side.
        // The system knows the angle that makes this camera level as it is held now; it goes to the engine with each picture.
        coordinator = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: nil)
        queue.async { [session] in session.startRunning() }
    }

    func stop() { queue.async { [session] in session.stopRunning() }; handler = nil; coordinator = nil }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard let pb = CMSampleBufferGetImageBuffer(sampleBuffer), let handler else { return }
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return }
        let stride = CVPixelBufferGetBytesPerRow(pb), h = CVPixelBufferGetHeight(pb)
        handler(PictureFrame(width: CVPixelBufferGetWidth(pb), height: h, bytesPerRow: stride, bgra: Data(bytes: base, count: stride * h),
                             rotation: Self.quarterTurns(Double(coordinator?.videoRotationAngleForHorizonLevelCapture ?? 0))))
    }

    /// An angle in degrees as the nearest quarter turn: 0, 90, 180 or 270.
    static func quarterTurns(_ degrees: Double) -> Int {
        let n = Int((degrees / 90).rounded()) % 4
        return (n < 0 ? n + 4 : n) * 90
    }
}

enum PixelConvert {
    /// BGRA pixel buffer to tightly packed RGBA.
    static func rgba(from pb: CVPixelBuffer) -> (Int, Int, Data)? {
        CVPixelBufferLockBaseAddress(pb, .readOnly); defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pb) else { return nil }
        let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb), stride = CVPixelBufferGetBytesPerRow(pb)
        var src = vImage_Buffer(data: base, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: stride)
        var out = Data(count: w * h * 4)
        let ok: Bool = out.withUnsafeMutableBytes { raw in
            var dst = vImage_Buffer(data: raw.baseAddress, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w * 4)
            var map: [UInt8] = [2, 1, 0, 3]   // B G R A -> R G B A
            return vImagePermuteChannels_ARGB8888(&src, &dst, &map, vImage_Flags(kvImageNoFlags)) == kvImageNoError
        }
        return ok ? (w, h, out) : nil
    }
}

/// A moving generated picture: the simulator has no camera, and UI and unit tests need frames.
final class TestPatternSource: PictureSource, @unchecked Sendable {
    let width: Int, height: Int
    private var timer: DispatchSourceTimer?
    init(width: Int = 320, height: Int = 180) { self.width = width; self.height = height }

    func frame(tick: Int) -> Data {
        var d = Data(count: width * height * 4)
        d.withUnsafeMutableBytes { p in
            let b = p.bindMemory(to: UInt8.self)
            for y in 0..<height { for x in 0..<width {
                let i = (y * width + x) * 4
                b[i] = UInt8((x * 255 / width + tick * 4) & 255); b[i + 1] = UInt8(y * 255 / height); b[i + 2] = 160; b[i + 3] = 255
            } }
        }
        return d
    }

    func start(_ handler: @escaping @Sendable (PictureFrame) -> Void) throws {
        var tick = 0
        let t = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "snapeye.testpattern"))
        t.schedule(deadline: .now(), repeating: .milliseconds(66))
        t.setEventHandler { [self] in
            var px = frame(tick: tick)
            px.withUnsafeMutableBytes { b in for i in stride(from: 0, to: b.count, by: 4) { b.swapAt(i, i + 2) } }     // RGBA to BGRA
            handler(PictureFrame(width: width, height: height, bytesPerRow: width * 4, bgra: px)); tick += 1
        }
        t.resume(); timer = t
    }
    func stop() { timer?.cancel(); timer = nil }
}
