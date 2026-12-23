import Foundation

/// The lenses a phone or tablet can send as its remote camera (design/CAMERA-SCREEN.md: a real camera app). The system is asked
/// what cameras there are (never a list of models); this file turns that answer into the short list the person chooses from,
/// with human names, and says whether there is anything to choose. It knows nothing of the capture system, so a test drives it.
public enum CameraLens: String, CaseIterable, Sendable {
    case front, back, ultraWide, telephoto

    /// The name in the menu: the same words the Studio's camera list uses (and already has in nine languages).
    public var name: String {
        switch self {
        case .front: return tr("Front camera")
        case .back: return tr("Back camera")
        case .ultraWide: return tr("Ultra-wide camera")
        case .telephoto: return tr("Telephoto camera")
        }
    }
}

/// One lens the device has, by the capture system's id for it.
public struct LensChoice: Identifiable, Equatable, Sendable {
    public var id: String
    public var lens: CameraLens
    public var name: String { lens.name }
    public init(id: String, lens: CameraLens) { self.id = id; self.lens = lens }
}

public enum CameraLenses {
    public enum Placement: Sendable { case front, back, other }
    public enum Glass: Sendable { case wide, ultraWide, telephoto, other }

    /// A camera as the capture system reports it.
    public struct Found: Equatable, Sendable {
        public var id: String
        public var placement: Placement
        public var glass: Glass
        public init(id: String, placement: Placement, glass: Glass) { self.id = id; self.placement = placement; self.glass = glass }
    }

    /// Which lens a camera is, or nil for one that is not offered (a combined camera that switches lenses by itself would list the
    /// same glass twice; an external camera has no place on the phone).
    public static func lens(of f: Found) -> CameraLens? {
        switch (f.placement, f.glass) {
        case (.front, .wide): return .front
        case (.back, .wide): return .back
        case (.back, .ultraWide): return .ultraWide
        case (.back, .telephoto): return .telephoto
        default: return nil
        }
    }

    /// The lenses to offer, in the order Front, Back, Ultra Wide, Telephoto, each once (the first camera found for it).
    public static func choices(from found: [Found]) -> [LensChoice] {
        var byLens: [CameraLens: LensChoice] = [:]
        for f in found {
            guard let l = lens(of: f), byLens[l] == nil else { continue }
            byLens[l] = LensChoice(id: f.id, lens: l)
        }
        return CameraLens.allCases.compactMap { byLens[$0] }
    }

    /// There is something to choose from when the device has more than front and back; with two, Flip says it all.
    public static func offersChoice(_ list: [LensChoice]) -> Bool { list.count >= 3 }

    /// The lens being used, from the id of the camera in use.
    public static func current(id: String?, in list: [LensChoice]) -> LensChoice? {
        guard let id else { return nil }
        return list.first { $0.id == id }
    }

    /// Flip with two lenses: the other of front and back, or back from any other lens.
    public static func flipped(from id: String?, in list: [LensChoice]) -> LensChoice? {
        let now = current(id: id, in: list)?.lens
        return list.first { $0.lens == (now == .front ? .back : .front) }
    }
}
