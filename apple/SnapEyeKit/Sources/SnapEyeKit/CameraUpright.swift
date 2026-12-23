import Foundation
import CoreGraphics

/// Which way up a camera picture is, as pure arithmetic (design/CAMERA-SCREEN.md 5.3). The phone camera screen turns its
/// preview with the system's rotation coordinator and stamps every sent frame with the same capture angle; this is the rule
/// it falls back on before the coordinator has spoken (a phone that starts lying flat), and the one the tests pin.
public enum CameraUpright {
    /// How the app's window is laid out. `landscapeRight`: the home indicator (or home button) is on the right.
    public enum Interface: Sendable, CaseIterable { case portrait, upsideDown, landscapeRight, landscapeLeft }
    public enum Position: Sendable, CaseIterable { case back, front }
    /// `phone`: a phone's or tablet's own camera, whose sensor is mounted sideways. `level`: a computer's camera or a camera
    /// plugged in, which already delivers its picture upright.
    public enum Mount: Sendable { case phone, level }

    /// The clockwise turn, in degrees (0, 90, 180 or 270), that stands a captured picture upright for a window laid out this way.
    public static func angle(interface: Interface, position: Position, mount: Mount) -> Int {
        if mount == .level { return 0 }
        switch interface {
        case .portrait: return 90
        case .upsideDown: return 270
        case .landscapeRight: return position == .back ? 0 : 180
        case .landscapeLeft: return position == .back ? 180 : 0
        }
    }

    /// How the device itself is held (`UIDevice.orientation`). `landscapeLeft`: the home indicator is on the right, which is the
    /// window laid out `landscapeRight`. `flat`: face up or down, or not known yet; the window's layout decides then.
    public enum Held: Sendable, CaseIterable { case portrait, upsideDown, landscapeLeft, landscapeRight, flat }

    /// The turn for a phone held this way with its window laid out that way: the way it is held when it says so, otherwise the
    /// window's. The same table for the back camera and the front, which differ by a half turn on their sides.
    public static func angle(held: Held, interface: Interface, position: Position, mount: Mount) -> Int {
        let layout: Interface
        switch held {
        case .portrait: layout = .portrait
        case .upsideDown: layout = .upsideDown
        case .landscapeLeft: layout = .landscapeRight
        case .landscapeRight: layout = .landscapeLeft
        case .flat: layout = interface
        }
        return angle(interface: layout, position: position, mount: mount)
    }

    /// What is still to be turned after the capture connection turned the picture by `applied` (the angle the system gave for
    /// `wanted`): nothing when it did, the whole turn when it could not. Never turned twice.
    public static func remainingTurn(wanted: Int, applied: Int) -> Int {
        let r = (wanted - applied) % 360
        return quarterTurns(Double(r < 0 ? r + 360 : r))
    }

    /// Whether a picture is mirrored. Only a front camera's own preview on the person's screen is (as a mirror would be); what is
    /// sent, switched to and recorded is never mirrored, so writing and faces read the right way round.
    public static func mirrors(_ position: Position, forPreview: Bool) -> Bool { forPreview && position == .front }

    /// An angle in degrees as the nearest quarter turn: 0, 90, 180 or 270.
    public static func quarterTurns(_ degrees: Double) -> Int {
        guard degrees.isFinite else { return 0 }
        let n = Int((degrees / 90).rounded()) % 4
        return (n < 0 ? n + 4 : n) * 90
    }
}

/// Where the camera screen's controls go (design/CAMERA-SCREEN.md 2.2).
public enum CameraLayout {
    public enum Edge: Sendable { case bottom, left, right }

    /// Bottom when the window is tall (or square); on a wide phone, the end with the home indicator, so the round control
    /// stays under the same thumb whichever way the phone is turned; on a wide tablet or computer window, the right.
    public static func controlEdge(size: CGSize, phone: Bool, interface: CameraUpright.Interface) -> Edge {
        guard size.width > size.height else { return .bottom }
        guard phone else { return .right }
        return interface == .landscapeLeft ? .left : .right
    }
}
