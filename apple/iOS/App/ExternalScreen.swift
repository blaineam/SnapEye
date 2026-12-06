import UIKit
import SwiftUI
import StudioHostC
import SnapEyeKit

/// A second screen (AirPlay to a TV, HDMI) registered with the engine as a slide output. The engine draws the picture
/// (RGBA, top row first) at the screen's pixel size and hands it over on its tick thread; this class copies it, shows it
/// on the main thread, and flashes the screen's own number when the operator presses Identify.
final class ExternalScreenController: @unchecked Sendable {
    let id: String
    let name: String
    let view = UIView()
    private let picture = UIImageView()
    private let identifyLabel = UILabel()
    private let lock = NSLock()
    private var pending: (data: Data, w: Int, h: Int)?
    private(set) var framesShown = 0
    private(set) var lastSize = (w: 0, h: 0)
    private(set) var identifying = false
    private var userBox: UnsafeMutableRawPointer?

    init(id: String, name: String, number: Int) {
        self.id = id; self.name = name
        view.backgroundColor = .clear          // the native audience view shows through until the engine sends a picture
        picture.backgroundColor = .black
        picture.contentMode = .scaleAspectFit
        picture.isHidden = true
        picture.frame = view.bounds; picture.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(picture)
        identifyLabel.text = "\(number)"
        identifyLabel.font = .systemFont(ofSize: 240, weight: .bold)
        identifyLabel.textColor = .white; identifyLabel.textAlignment = .center
        identifyLabel.backgroundColor = UIColor.black.withAlphaComponent(0.6)
        identifyLabel.isHidden = true
        identifyLabel.frame = view.bounds; identifyLabel.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        identifyLabel.accessibilityIdentifier = "external-identify"
        view.addSubview(identifyLabel)
    }

    /// Register with the engine. `pixels` is the screen's native size.
    @discardableResult
    func register(pixels: CGSize, content: String = "slides") -> Bool {
        let user = Unmanaged.passRetained(self).toOpaque()
        userBox = user
        let rc = se_screen_register(id, name, "display", content, UInt32(pixels.width), UInt32(pixels.height), user, { user, w, h, rgba, _ in
            guard let user, let rgba else { return 1 }
            let c = Unmanaged<ExternalScreenController>.fromOpaque(user).takeUnretainedValue()
            c.enqueue(Data(bytes: rgba, count: Int(w) * Int(h) * 4), Int(w), Int(h))
            return 0
        }, { user, on in
            guard let user else { return }
            Unmanaged<ExternalScreenController>.fromOpaque(user).takeUnretainedValue().identify(on != 0)
        })
        if rc != 0 { Unmanaged<ExternalScreenController>.fromOpaque(user).release(); userBox = nil }
        return rc == 0
    }

    func resize(_ pixels: CGSize) { se_screen_resize(id, UInt32(pixels.width), UInt32(pixels.height)) }

    func unregister() {
        se_screen_unregister(id)
        if let u = userBox { Unmanaged<ExternalScreenController>.fromOpaque(u).release(); userBox = nil }
    }

    /// Engine tick thread: copy and hand over, never block.
    func enqueue(_ data: Data, _ w: Int, _ h: Int) {
        lock.lock(); pending = (data, w, h); lock.unlock()
        DispatchQueue.main.async { [self] in show() }
    }

    private func show() {
        lock.lock(); let p = pending; pending = nil; lock.unlock()
        guard let p, let provider = CGDataProvider(data: p.data as CFData),
              let image = CGImage(width: p.w, height: p.h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: p.w * 4,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
                                  provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent) else { return }
        picture.image = UIImage(cgImage: image)
        picture.isHidden = false
        framesShown += 1; lastSize = (p.w, p.h)
    }

    func identify(_ on: Bool) {
        DispatchQueue.main.async { [self] in identifying = on; identifyLabel.isHidden = !on }
    }
}

/// The scenes iOS gives an external display: each becomes an engine screen while it is connected.
@MainActor
enum ExternalScreens {
    private static var controllers: [ObjectIdentifier: ExternalScreenController] = [:]
    private static var counter = 1

    static func connect(_ scene: UIWindowScene, host: UIView) -> ExternalScreenController {
        counter += 1
        let c = ExternalScreenController(id: "display-ext-\(counter)", name: trf("External display %lld", counter - 1), number: counter)
        let screen = scene.screen
        let px = CGSize(width: screen.nativeBounds.width, height: screen.nativeBounds.height)
        c.view.frame = host.bounds; c.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.addSubview(c.view)
        c.register(pixels: px)
        controllers[ObjectIdentifier(scene)] = c
        return c
    }

    static func disconnect(_ scene: UIScene) {
        if let c = controllers.removeValue(forKey: ObjectIdentifier(scene)) { c.unregister(); c.view.removeFromSuperview() }
    }
}
