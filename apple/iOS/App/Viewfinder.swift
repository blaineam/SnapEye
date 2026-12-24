import SwiftUI
import AVFoundation
import UIKit
import SnapEyeKit

/// The camera screen's one picture view (design/CAMERA-SCREEN.md 5.1): a capture session's own preview layer, turned upright by
/// the system's rotation coordinator in every orientation, mirrored for a front camera by the layer itself. Used for "Try
/// without a computer" (the screen's own session) and for a paired session (the WebRTC capturer's session, so the preview is
/// exactly the camera being sent).
struct Viewfinder: UIViewRepresentable {
    let session: AVCaptureSession
    let device: AVCaptureDevice?
    var fit = false

    func makeUIView(context: Context) -> ViewfinderView { ViewfinderView() }
    func updateUIView(_ v: ViewfinderView, context: Context) { v.show(session: session, device: device, fit: fit) }
    static func dismantleUIView(_ v: ViewfinderView, coordinator: ()) { v.release() }
}

final class ViewfinderView: UIView {
    override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    var preview: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    private var coordinator: AVCaptureDevice.RotationCoordinator?
    private var observation: NSKeyValueObservation?
    private var deviceID: String?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .black
        isUserInteractionEnabled = false
    }
    required init?(coder: NSCoder) { fatalError() }

    func show(session: AVCaptureSession, device: AVCaptureDevice?, fit: Bool) {
        if preview.session !== session { preview.session = session; deviceID = nil }
        preview.videoGravity = fit ? .resizeAspect : .resizeAspectFill
        guard let device, device.uniqueID != deviceID else { return }
        // A new camera (a flip, a choice by name): a new coordinator, since the angle depends on how that camera is mounted.
        deviceID = device.uniqueID
        observation?.invalidate()
        let c = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: preview)
        coordinator = c
        observation = c.observe(\.videoRotationAngleForHorizonLevelPreview, options: [.initial, .new]) { [weak self] _, _ in
            DispatchQueue.main.async { self?.turn() }
        }
        // The layer's connection is made when the session takes the camera; try again once it has.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in self?.turn() }
    }

    private func turn() {
        guard let c = coordinator, let connection = preview.connection else { return }
        let angle = c.videoRotationAngleForHorizonLevelPreview
        if connection.isVideoRotationAngleSupported(angle), connection.videoRotationAngle != angle { connection.videoRotationAngle = angle }
    }

    override func layoutSubviews() { super.layoutSubviews(); turn() }

    /// Taking the session off the layer waits for the session's own queue, and that is busy for seconds while the camera is starting
    /// (`startRunning`): on the main thread it froze the app when the Camera tab was left for another tab. Done on a queue of its own.
    func release() {
        observation?.invalidate(); observation = nil; coordinator = nil
        let layer = preview
        DispatchQueue.global(qos: .userInitiated).async { layer.session = nil }
    }
}

/// Reports how the window is laid out (which way the home indicator is) whenever it lays out, so the controls can sit at the
/// home-indicator end of a phone in landscape.
struct InterfaceProbe: UIViewRepresentable {
    var onChange: (CameraUpright.Interface) -> Void
    func makeUIView(context: Context) -> ProbeView { let v = ProbeView(); v.onChange = onChange; return v }
    func updateUIView(_ v: ProbeView, context: Context) { v.onChange = onChange; v.report() }

    final class ProbeView: UIView {
        var onChange: ((CameraUpright.Interface) -> Void)?
        private var last: CameraUpright.Interface?
        override init(frame: CGRect) { super.init(frame: frame); isUserInteractionEnabled = false; isAccessibilityElement = false }
        required init?(coder: NSCoder) { fatalError() }
        override func layoutSubviews() { super.layoutSubviews(); report() }
        override func didMoveToWindow() { super.didMoveToWindow(); report() }
        func report() {
            guard let o = window?.windowScene?.interfaceOrientation else { return }
            let i = CameraUpright.Interface(o)
            guard i != last else { return }
            last = i
            DispatchQueue.main.async { [weak self] in self?.onChange?(i) }
        }
    }
}

extension CameraUpright.Interface {
    init(_ o: UIInterfaceOrientation) {
        switch o {
        case .portraitUpsideDown: self = .upsideDown
        case .landscapeLeft: self = .landscapeLeft
        case .landscapeRight: self = .landscapeRight
        default: self = .portrait
        }
    }
    /// The way the app's frontmost window is laid out now.
    @MainActor static var current: Self {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        return Self(scene?.interfaceOrientation ?? .portrait)
    }
}

/// The phone's own camera, shown on this screen only ("Try without a computer"): the real picture, nothing sent anywhere.
/// No microphone, no data output and no link: the session has one camera input and is drawn by the viewfinder alone.
@MainActor
final class LocalCameraPreview: ObservableObject {
    let session = AVCaptureSession()
    @Published var position: AVCaptureDevice.Position = .back
    @Published private(set) var device: AVCaptureDevice?
    @Published var available = true
    @Published var denied = false
    private var input: AVCaptureDeviceInput?

    /// Front and back both exist, so Flip means something.
    var canFlip: Bool {
        AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .front) != nil
            && AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back) != nil
    }

    func start() async {
        // No camera at all (a simulator): show the sample picture and do not ask for access to nothing.
        guard AVCaptureDevice.default(for: .video) != nil else { available = false; return }
        guard await AVCaptureDevice.requestAccess(for: .video) else { denied = true; return }
        denied = false
        if session.isMultitaskingCameraAccessSupported { session.isMultitaskingCameraAccessEnabled = true }
        configure(position)
        let s = session
        DispatchQueue.global(qos: .userInitiated).async { s.startRunning() }
    }
    func stop() { let s = session; DispatchQueue.global(qos: .userInitiated).async { s.stopRunning() } }
    func flip() { configure(position == .back ? .front : .back) }

    /// A lens chosen by its system id.
    func use(deviceID: String) {
        guard let d = AVCaptureDevice(uniqueID: deviceID) else { return }
        configure(d.position == .unspecified ? position : d.position, device: d)
    }

    private func configure(_ p: AVCaptureDevice.Position, device chosen: AVCaptureDevice? = nil) {
        guard let device = chosen ?? AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: p) ?? AVCaptureDevice.default(for: .video),
              let new = try? AVCaptureDeviceInput(device: device) else { available = false; return }   // the simulator has no camera
        session.beginConfiguration()
        if let input { session.removeInput(input) }
        if session.canAddInput(new) { session.addInput(new); input = new }
        session.commitConfiguration()
        position = p; available = true; self.device = device
    }
}

/// The stand-in for a camera picture (a simulator has none; UI tests and store captures; a device without a camera): sky over
/// darker ground with a horizon line and an arrow pointing up, so a picture laid out sideways is plain to see.
struct DemoPicture: View {
    var body: some View {
        GeometryReader { g in
            let w = g.size.width, h = g.size.height, horizon = h * 0.62
            ZStack(alignment: .topLeading) {
                LinearGradient(colors: [Color(red: 0.07, green: 0.12, blue: 0.30), Color(red: 0.22, green: 0.42, blue: 0.66)],
                               startPoint: .top, endPoint: .bottom)
                    .frame(width: w, height: horizon)
                LinearGradient(colors: [Color(red: 0.07, green: 0.18, blue: 0.20), Color(red: 0.03, green: 0.07, blue: 0.09)],
                               startPoint: .top, endPoint: .bottom)
                    .frame(width: w, height: h - horizon).offset(y: horizon)
                Rectangle().fill(Color.white.opacity(0.55)).frame(width: w, height: 2).offset(y: horizon - 1)
                Circle().fill(Color.white.opacity(0.85)).frame(width: min(w, h) * 0.10)
                    .offset(x: w * 0.72, y: horizon * 0.30)
                Image(systemName: "arrow.up").font(.system(size: max(24, min(w, h) * 0.08), weight: .bold)).foregroundStyle(.white)
                    .frame(width: w).offset(y: h * 0.14)
            }
            .frame(width: w, height: h, alignment: .topLeading).clipped()
        }
    }
}
