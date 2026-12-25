import Foundation

// The person's own choice of camera quality, picture detail and output size (Studio settings).
//
// The rule behind all of it: SnapEye never takes quality away to save heat on its own account. "Automatic" is the way it was
// before this setting (the cameras start at 720p and go down the steps when the device is warm or the cameras cost too much);
// a fixed choice is never lowered by heat. The device's heat is still reported (the note, and the system's own stop when it
// has to), so the person knows, but the choice is theirs.
//
// What can be chosen is what the device offers: the sizes and rates come from the camera's real formats, and a choice the
// device cannot do is shown with the reason, never silently replaced by another.

/// How the cameras' picture size and rate are chosen. `nil` is Automatic for that part.
public struct CameraQuality: Equatable, Sendable, Codable {
    /// The picture height in lines (540, 720, 1080 or 2160), or nil for Automatic.
    public var height: Int?
    /// Pictures a second (15, 24 or 30), or nil for Automatic.
    public var fps: Int?
    public init(height: Int? = nil, fps: Int? = nil) { self.height = height; self.fps = fps }

    public static let automatic = CameraQuality()
    /// Nothing is fixed: the way the cameras ran before this setting existed.
    public var isAutomatic: Bool { height == nil && fps == nil }
    /// Size and rate are both fixed: neither the device's heat nor the budget steps change the format.
    public var isFullyFixed: Bool { height != nil && fps != nil }

    /// The sizes offered, in lines. 2160 is full 4K (3840 by 2160).
    public static let heights = [540, 720, 1080, 2160]
    /// The rates offered. 60 is a choice for whoever wants it (hot and heavy): never the default, never chosen for the person, and
    /// offered only where a camera's formats can do it. The Studio's program runs at 60 only when 60 is chosen (at once, or after a running recording ends;
    /// SnapEye opens); until then its turn is 33 ms, so a camera at 60 beside it is only extra work.
    public static let rates = [15, 24, 30, 60]

    public static func name(height: Int) -> String {
        switch height {
        case 2160: return tr("4K (2160p)")
        case 1080: return tr("1080p")
        case 720: return tr("720p")
        default: return tr("540p")
        }
    }

    public static let key = "studio.cameraQuality"
    public static func load(_ d: UserDefaults = .standard) -> CameraQuality {
        guard let data = d.data(forKey: key), let q = try? JSONDecoder().decode(CameraQuality.self, from: data) else { return .automatic }
        // A stored value that is not one of the choices (an older or hand-made one) is Automatic for that part.
        return CameraQuality(height: q.height.flatMap { heights.contains($0) ? $0 : nil }, fps: q.fps.flatMap { rates.contains($0) ? $0 : nil })
    }
    public func save(_ d: UserDefaults = .standard) {
        if isAutomatic { d.removeObject(forKey: Self.key) } else if let data = try? JSONEncoder().encode(self) { d.set(data, forKey: Self.key) }
    }
}

/// Whether a camera can do a quality, and how.
public enum CameraQualityOffer: Equatable, Sendable {
    /// In the shared multi-camera session, beside other cameras.
    case together
    /// Only in a session of its own: the camera runs alone (the system does not allow this format in a multi-camera session).
    case aloneOnly
    /// This camera has no such format.
    case none
}

extension CameraPlan {
    /// The step as the person's quality leaves it: a fixed part is the choice, the rest is the step's.
    public static func step(_ index: Int, quality q: CameraQuality) -> CameraFormatStep {
        let base = steps[min(max(index, 0), steps.count - 1)]
        return CameraFormatStep(maxHeight: q.height ?? base.maxHeight, fps: q.fps ?? base.fps)
    }

    /// The last step worth trying. With size and rate both fixed no step changes anything, so there is only the first.
    public static func lastStep(quality q: CameraQuality) -> Int { q.isFullyFixed ? 0 : steps.count - 1 }

    /// The first step the cameras start at: heat's or the camera count's under Automatic; a fixed quality is not lowered by
    /// either (a part left on Automatic still follows them).
    public static func startFloor(heat: Int, cameras: Int, quality q: CameraQuality) -> Int {
        q.isFullyFixed ? 0 : max(heat, startStep(cameras: cameras))
    }

    /// Is this a picture of the shape the Studio wants?
    private static func sixteenNine(_ f: CameraFormatInfo) -> Bool { abs(Double(f.width) / Double(max(f.height, 1)) - 16.0 / 9.0) < 0.02 }

    /// The format for a FIXED height: exactly that many lines, 16:9. Nil when there is none: a fixed choice never becomes a
    /// smaller picture on its own. The rate is the step's (inside what the format can do), then binned, then the cheapest.
    public static func pickExact(_ formats: [CameraFormatInfo], step: CameraFormatStep, multiCam: Bool) -> Int? {
        let usable = formats.indices.filter { (!multiCam || formats[$0].multiCam) && formats[$0].height == step.maxHeight && sixteenNine(formats[$0]) }
        func rank(_ f: CameraFormatInfo) -> [Double] {
            let rate = f.minFPS <= Double(step.fps) + 0.01 && f.maxFPS >= Double(step.fps) - 0.01
            return [rate ? 0 : 1, f.binned ? 0 : 1, f.maxFPS, Double(f.width)]
        }
        return usable.min { rank(formats[$0]).lexicographicallyPrecedes(rank(formats[$1])) }
    }

    /// The format for a step under a quality: the tallest-not-over pick of before when the height is Automatic, the exact one
    /// when it is fixed. Nil: no such format (only possible for a fixed height).
    public static func pickFormat(_ formats: [CameraFormatInfo], step: CameraFormatStep, multiCam: Bool, quality q: CameraQuality) -> Int? {
        q.height == nil ? pickFormat(formats, step: step, multiCam: multiCam) : pickExact(formats, step: step, multiCam: multiCam)
    }

    /// A rate is only allowed when the format can do it: a fixed rate the format cannot do is not offered.
    public static func canDo(_ f: CameraFormatInfo, fps: Int) -> Bool { f.minFPS <= Double(fps) + 0.01 && f.maxFPS >= Double(fps) - 0.01 }

    /// What this camera, with these formats, can do of a quality.
    public static func offer(_ formats: [CameraFormatInfo], quality q: CameraQuality, multiCamDevice: Bool) -> CameraQualityOffer {
        guard let h = q.height else {
            // Only a fixed rate to check: any format that can do it.
            guard let r = q.fps else { return .together }
            let ok = formats.filter { canDo($0, fps: r) }
            if ok.isEmpty { return .none }
            return !multiCamDevice || ok.contains { $0.multiCam } ? .together : .aloneOnly
        }
        let fits = formats.filter { fm in fm.height == h && sixteenNine(fm) && (q.fps.map { r in canDo(fm, fps: r) } ?? true) }
        if fits.isEmpty { return .none }
        return !multiCamDevice || fits.contains { $0.multiCam } ? .together : .aloneOnly
    }
}

/// One entry of the quality menu.
public struct CameraQualityOption: Equatable, Identifiable, Sendable {
    /// Lines (540 ... 2160) or pictures a second.
    public var value: Int
    public var title: String
    public var available: Bool
    /// Why it is not available, or a caution when it is (works with one camera at a time).
    public var note: String?
    public var id: Int { value }
}

/// The menus, built from what the device's cameras really offer.
public enum CameraQualityMenu {
    /// The sizes. `cameras` are the formats of every camera the Studio can use. An entry is available when at least one camera offers it;
    /// when it only works alone (the system's multi-camera session does not allow the format) it says so.
    public static func sizes(cameras: [[CameraFormatInfo]], rate: Int?, multiCamDevice: Bool) -> [CameraQualityOption] {
        CameraQuality.heights.map { h in
            let offers = cameras.map { CameraPlan.offer($0, quality: CameraQuality(height: h, fps: rate), multiCamDevice: multiCamDevice) }
            let name = CameraQuality.name(height: h)
            if offers.contains(.together) { return CameraQualityOption(value: h, title: name, available: true, note: nil) }
            if offers.contains(.aloneOnly) {
                return CameraQualityOption(value: h, title: name, available: true,
                                           note: tr("Works with one camera at a time on this device."))
            }
            return CameraQualityOption(value: h, title: name, available: false,
                                       note: rate == nil ? tr("No camera on this device offers this size.") : tr("No camera on this device offers this size at this rate."))
        }
    }

    /// The rates for the chosen size (or any size).
    public static func rates(cameras: [[CameraFormatInfo]], height: Int?, multiCamDevice: Bool) -> [CameraQualityOption] {
        CameraQuality.rates.map { r in
            let offers = cameras.map { CameraPlan.offer($0, quality: CameraQuality(height: height, fps: r), multiCamDevice: multiCamDevice) }
            let name = trf("%lld pictures a second", r)
            if offers.contains(.together) { return CameraQualityOption(value: r, title: name, available: true, note: nil) }
            if offers.contains(.aloneOnly) {
                return CameraQualityOption(value: r, title: name, available: true, note: tr("Works with one camera at a time on this device."))
            }
            return CameraQualityOption(value: r, title: name, available: false, note: tr("No camera on this device offers this rate at this size."))
        }
    }
}

/// The detail of the pictures the Studio hands the screen (the program and preview you look at). What is recorded and streamed is
/// made at the output size and never depends on this.
public enum PictureDetail: String, Equatable, Sendable, CaseIterable {
    /// The screen's own size up to 1920 by 1080 (1280 by 720 on a device under 4 GB of memory).
    case automatic
    /// The screen's own pixels, up to 3840 wide, on any device. More copies and more memory: the person chose it.
    case full

    public static let key = "studio.pictureDetail"
    public static func load(_ d: UserDefaults = .standard) -> PictureDetail { d.string(forKey: key).flatMap(PictureDetail.init) ?? .automatic }
    public func save(_ d: UserDefaults = .standard) { if self == .automatic { d.removeObject(forKey: Self.key) } else { d.set(rawValue, forKey: Self.key) } }

    /// The size of the program and preview pictures: what this screen can show of a 16:9 picture (its long edge in pixels).
    public func viewSize(longEdge: Int, memory: UInt64) -> (width: Int, height: Int) {
        let cap = self == .full ? 3840 : (memory < 4_000_000_000 ? 1280 : 1920)
        let w = max(640, min(longEdge, cap)) / 2 * 2
        return (w, w * 9 / 16 / 2 * 2)
    }
}

/// The size the Studio makes its program at, and so what it records and streams.
public enum OutputSize: String, Equatable, Sendable, CaseIterable {
    /// The project's own canvas (1920 by 1080).
    case automatic, p720, p1080, p2160

    public static let key = "studio.outputSize"
    public static func load(_ d: UserDefaults = .standard) -> OutputSize { d.string(forKey: key).flatMap(OutputSize.init) ?? .automatic }
    public func save(_ d: UserDefaults = .standard) { if self == .automatic { d.removeObject(forKey: Self.key) } else { d.set(rawValue, forKey: Self.key) } }

    /// The canvas, or nil for the project's own.
    public var dimensions: (width: Int, height: Int)? {
        switch self {
        case .automatic: return nil
        case .p720: return (1280, 720)
        case .p1080: return (1920, 1080)
        case .p2160: return (3840, 2160)
        }
    }
    public var title: String {
        switch self {
        case .automatic: return tr("Automatic")
        case .p720: return tr("720p")
        case .p1080: return tr("1080p")
        case .p2160: return tr("4K (2160p)")
        }
    }

    /// Memory (bytes) a 4K program needs: the picture is 33 MB a frame and several are alive at once (camera pictures, the program,
    /// the recording and the stream). Below this the choice is not offered. This figure is a judgement, not a measurement: a 4K
    /// program has only been run on a computer here.
    public static let memoryFor4K: UInt64 = 6_000_000_000

    /// Can this device make this size? `encoder` is whether the system's video encoder takes 3840 by 2160 here (asked at run time).
    /// Returns the reason in words when not.
    public func unavailable(memory: UInt64, encoder4K: Bool) -> String? {
        guard self == .p2160 else { return nil }
        if memory < Self.memoryFor4K { return tr("This device does not have enough memory for a 4K program.") }
        if !encoder4K { return tr("This device's video encoder does not take 4K.") }
        return nil
    }
}

/// The note shown when the device is warm and the person has fixed the quality: the cameras were not lowered.
extension CameraThermal {
    public static func note(step: Int, quality q: CameraQuality) -> String? {
        if q.isAutomatic { return note(step: step) }
        if step <= 0 { return nil }
        if q.isFullyFixed {
            return step >= CameraPlan.steps.count - 1
                ? tr("This device is hot. Your camera quality is fixed, so SnapEye did not lower it, and the system may stop the cameras. Choose Automatic or let the device cool.")
                : tr("This device is warm. Your camera quality is fixed, so SnapEye did not lower it.")
        }
        return tr("This device is warm, so SnapEye lowered the part of the camera quality you left on Automatic.")
    }
}

/// What this device can carry, said before it is tried. A combination it cannot carry is switched off with the reason (and one found
/// saved from a device with more memory is dropped back to Automatic): 4K and 60 pictures a second move about 33 MB frames
/// 60 times a second through several copies, and an app that runs out of memory is closed by the system. The figures are judgements
/// (a 4K frame is 33 MB, 60 a second is twice the copies of 30), NOT measurements: nothing here has run 4K at 60 on a phone. They are
/// constants to move when the owner's phone has been tried. This is never about heat.
public enum QualityGuard {
    public static let memoryFor60: UInt64 = 4_000_000_000
    public static let memoryFor4KAt60: UInt64 = 8_000_000_000

    /// The reason a camera quality plus an output size cannot be carried, or nil.
    public static func problem(quality q: CameraQuality, output: OutputSize, memory: UInt64) -> String? {
        let heavy = q.height == 2160 || output == .p2160
        if q.fps == 60 && heavy && memory < memoryFor4KAt60 { return tr("4K at 60 pictures a second needs more memory than this device has.") }
        if q.fps == 60 && memory < memoryFor60 { return tr("60 pictures a second needs more memory than this device has.") }
        return nil
    }

    /// A heavy recording, said BEFORE it starts (never a refusal: the person can record anyway, and nothing is lowered). Saving every
    /// source as its own file runs one video encoder per source beside the program's. Evidence, owner's iPhone 2026-12-24: with three
    /// cameras and two more sources saved separately, all three camera files stopped 0.1 to 0.6 s in ("no picture memory") at 1080p 30 and
    /// at 4K 60, while the same scene with the switch off recorded cleanly at 1080p 30. The thresholds are judgements from that
    /// (three cameras separately, or two with 4K or 60 pictures a second), not measurements of the limit; move them when it is measured.
    public static func recordingNotice(output: OutputSize, fps: Int, separateFiles: Bool, cameras: Int) -> String? {
        guard separateFiles else { return nil }
        let heavy = output == .p2160 || fps >= 60
        guard cameras >= 3 || (cameras >= 2 && heavy) else { return nil }
        return heavy
            ? tr("Saving each camera as its own file, at this size and rate, is more than this phone's video encoder may manage. The cameras' own files could stop early, or the picture rate could drop. The main recording is saved either way. You can turn off Record each source separately in the Output sheet, choose 1080p, or record anyway.")
            : tr("Saving each of your cameras as its own file is more than this phone's video encoder may manage. The cameras' own files could stop early. The main recording is saved either way. You can turn off Record each source separately in the Output sheet, or record anyway.")
    }

    /// A stored choice this device cannot carry now becomes Automatic for the part that cannot be.
    public static func safe(_ q: CameraQuality, output: OutputSize, memory: UInt64) -> CameraQuality {
        problem(quality: q, output: output, memory: memory) == nil ? q : CameraQuality(height: q.height, fps: nil)
    }
}

extension CameraQualityMenu {
    /// The menus with the device's limits applied: an option the memory cannot carry beside the other choices is off, with the reason.
    public static func limited(_ options: [CameraQualityOption], kind: Kind, current q: CameraQuality, output: OutputSize, memory: UInt64) -> [CameraQualityOption] {
        options.map { o in
            guard o.available else { return o }
            var t = q
            switch kind { case .size: t.height = o.value; case .rate: t.fps = o.value }
            guard let why = QualityGuard.problem(quality: t, output: output, memory: memory) else { return o }
            var r = o; r.available = false; r.note = why; return r
        }
    }
    public enum Kind { case size, rate }
}
