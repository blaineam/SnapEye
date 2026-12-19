import Foundation
import ImageIO
import CoreGraphics
import AVFoundation
import SnapEyeKit

/// Loads the sample production into the engine (design/demo-studio, bundled as "demo-studio") when the person asks for it (the
/// welcome's "Load the sample project", or a capture or test that names it), keeps its pictures moving, and clears it on
/// request. Adds only `demo-` things; a saved set-up is never changed. Nothing here loads by itself: the engine keeps the
/// samples in a reopened session only when they were chosen (`project_samples`), and takes them out of one where they were not.
@MainActor
final class DemoStudioLoader {
    static let loadedKey = "studio.demo.loaded", clearedKey = "studio.demo.cleared"
    /// A phone draws the samples at 1280x720 (several photographs ten times a second; 1920x1080 costs memory and battery for little).
    nonisolated static let pushWidth = 1280, pushHeight = 720
    let host: StudioHost
    let defaults: UserDefaults
    private(set) var manifest: DemoStudioManifest?
    private let folder: URL
    private var pictures: [String: CGImage] = [:]
    private var motions: [String: DemoStudioManifest.Motion] = [:]
    private var scenePicture: [String: String] = [:]   // scene source id -> picture source id
    private var beds: [String: [Float]] = [:]
    private var channelBed: [String: String] = [:]
    private var bedPos: [String: Int] = [:]
    private var task: Task<Void, Never>?
    private(set) var lastRefusals: [String] = []
    /// Manifest clip id -> the id the engine gave the imported clip (it names it after the file).
    private var importedClips: [String: String] = [:]
    private func clipIDs() -> [String] {
        (((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []).filter { $0["kind"] as? String == "clip" }.compactMap { $0["id"] as? String }
    }

    init(host: StudioHost, folder: URL? = nil, defaults: UserDefaults = .standard) {
        self.host = host; self.defaults = defaults
        self.folder = folder ?? Bundle.main.url(forResource: "demo-studio", withExtension: nil) ?? URL(fileURLWithPath: "/nonexistent")
        manifest = try? DemoStudioManifest.load(from: self.folder)
    }

    var available: Bool { manifest != nil }
    static let addedKey = "studio.demo.added", removedKey = "studio.demo.removed"
    var removedByHand: Set<String> {
        // picture sources can never have been deleted by hand (they are not listed); an earlier build remembered them as deleted
        Set(defaults.stringArray(forKey: Self.removedKey) ?? []).subtracting(manifest?.pictureSources().map(\.id) ?? [])
    }
    private var added: Set<String> { Set(defaults.stringArray(forKey: Self.addedKey) ?? []) }

    /// Remember samples the person deleted by hand (they were added and are no longer there), so they do not come back.
    func noteRemovals(presentIDs: Set<String>) {
        let gone = added.subtracting(presentIDs)
        guard !gone.isEmpty else { return }
        defaults.set(Array(removedByHand.union(gone)), forKey: Self.removedKey)
        defaults.set(Array(added.subtracting(gone)), forKey: Self.addedKey)
    }

    /// Every id of the scenes, channels, overlays, cues and clips the engine lists now.
    func presentIDs() -> Set<String> {
        let items = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []
        return Set(items.compactMap { $0["id"] as? String })
    }

    /// Build the production in the engine: the person asked for the samples (or a capture or test names them). Nothing that is
    /// already there is touched. A set-up that still holds some samples (a reopened session, or one where the person made a
    /// sample their own) gets the rest added, so the choice is never lost; one of the person's own with no sample in it gets none.
    @discardableResult func load() -> Bool {
        guard let m = manifest else { return false }
        loadPictures(m)
        lastRefusals = []
        let items = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []
        func ids(_ k: String) -> [String] { items.filter { $0["kind"] as? String == k }.compactMap { $0["id"] as? String } }
        let there = Set(items.compactMap { $0["id"] as? String }.filter(DemoStudioManifest.isSample))
        let restored = (ids("scene") + ids("source")).contains(where: DemoStudioManifest.isSample)
        if !restored && DemoStudioPlan.hasOwnSetup(sceneIDs: ids("scene"), sourceIDs: ids("source")) { return false }
        // The person asked for the samples: the engine writes that down, so the session keeps them at the next launch (a
        // session that holds samples nobody chose is opened without them).
        _ = host.dispatch(["op": "press", "id": "project_samples", "arg": ["on": true]])
        let steps = DemoStudioPlan.steps(m, folder: folder, skipping: removedByHand.union(there))
        for step in steps {
            // A picture source is not listed as an item, so a reopened session may still have it: a second add is refused, harmlessly.
            if restored, case .press("source_add", let a) = step, a["scene"] == .bool(false) {
                _ = host.dispatch(["op": "press", "id": "source_add", "arg": a.mapValues(\.any)]); continue
            }
            run(step)
        }
        if !restored {
            dropStarterPlaceholders()
            if let st = m.start {          // the opening state: the program scene on air, the next one in preview
                _ = press("preview:" + st.program, [:]); _ = press("cut", [:]); _ = press("preview:" + st.preview, [:])
                for overlay in m.overlays_on?[st.program] ?? [] { _ = press("overlay_show", ["id": overlay]) }
            }
        }
        for s in m.scenes { if let first = s.layers.first { scenePicture[s.id] = first.source } }
        // Only what the engine lists as items can later be found missing: picture sources are never listed, and must not
        // be mistaken for samples the person deleted.
        let now = presentIDs()
        defaults.set(Array(added.intersection(now).union(Set(steps.compactMap(DemoStudioPlan.addedID)).intersection(now))), forKey: Self.addedKey)
        defaults.set(true, forKey: Self.loadedKey)
        startFeeding()
        return true
    }

    /// The engine reopens the last session (saved beside the keys): a set-up that already holds the samples gets its pictures back
    /// (the saved sample sources start without a picture) and nothing is added a second time. False when it holds none.
    @discardableResult func resumeIfRestored() -> Bool {
        guard let m = manifest else { return false }
        let items = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []
        let ids = items.filter { ["scene", "source"].contains($0["kind"] as? String ?? "") }.compactMap { $0["id"] as? String }
        guard ids.contains(where: DemoStudioManifest.isSample) else { return false }
        loadPictures(m)
        for s in m.scenes { if let first = s.layers.first { scenePicture[s.id] = first.source } }
        startFeeding()
        return true
    }

    /// A blank studio starts with one empty scene, and the engine's test rig with flat colour placeholder scenes, an unused
    /// rundown and two empty microphones; with the sample studio on screen they only get in the way. (This runs after the
    /// samples are in, so the program is already a sample. Clearing the samples puts the one empty scene back.)
    private func dropStarterPlaceholders() {
        // the blank studio's empty scene, only as the engine made it: one the person renamed or put something in stays
        let items = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []
        let named = items.contains { $0["kind"] as? String == "scene" && $0["id"] as? String == "scene-1" && $0["name"] as? String == "Scene 1" }
        // (a layout the person gave it, with a camera of theirs in a slot, is something put in too)
        let laidOut = items.contains { $0["kind"] as? String == "scene_layout" && $0["scene"] as? String == "scene-1" }
        if named && !laidOut && items.filter({ $0["kind"] as? String == "layer" && $0["scene"] as? String == "scene-1" }).count <= 1 {
            _ = host.dispatch(["op": "press", "id": "source_remove", "arg": ["id": "scene-1"]])
        }
        for cue in ["welcome", "message", "close"] { _ = host.dispatch(["op": "press", "id": "cue_remove", "arg": ["id": cue]]) }
        for source in ["cam1", "cam2", "standby"] { _ = host.dispatch(["op": "press", "id": "source_remove", "arg": ["id": source]]) }   // takes wide, close-up and stand by with them
        for mic in ["mic1", "mic2"] { _ = host.dispatch(["op": "press", "id": "channel_remove", "arg": ["id": mic]]) }
    }

    private func press(_ id: String, _ arg: [String: Any]) -> [String: Any]? {
        let r = host.dispatch(["op": "press", "id": id, "arg": arg])
        if r?["ok"] as? Bool != true { lastRefusals.append("\(id): \((r?["error"] as? String) ?? "refused")") }
        return r
    }

    private func run(_ step: DemoStep) {
        switch step {
        case .press(let id, var args) where id == "media_scene":
            // the engine names an imported clip after its file; use the id it really gave
            if case .string(let want)? = args["id"], let real = importedClips[want] { args["id"] = .string(real) }
            _ = press(id, args.mapValues(\.any))
        case .press(let id, let args) where id == "media_import":
            let before = Set(clipIDs())
            _ = press(id, args.mapValues(\.any))
            if case .string(let want)? = args["id"], let new = clipIDs().first(where: { !before.contains($0) }) { importedClips[want] = new }
        case .press(let id, let args): _ = press(id, args.mapValues(\.any))
        case .set(let id, let value):
            let r = host.dispatch(["op": "set_option", "id": id, "value": value.any])
            if r?["ok"] as? Bool != true { lastRefusals.append("\(id): \((r?["error"] as? String) ?? "refused")") }
        case .layers(let scene, let tiles):
            let wire = tiles.map { t -> [String: Any] in
                ["slot": t.slot, "rect": ["x": t.rect[0], "y": t.rect[1], "w": t.rect[2], "h": t.rect[3]], "z": 0,
                 // border width is a fraction of the canvas width, colour 0-255, corner radius a fraction of the tile's shorter side
                 "style": t.frame ? ["border": ["width": 0.003, "color": [255, 255, 255]], "corner_radius": 0.06, "shadow": true] : [:]]
            }
            _ = press("layout_save", ["name": "Sample \(scene)", "tiles": wire])
            let layouts = ((host.dispatch(["op": "state"])?["state"] as? [String: Any])?["items"] as? [[String: Any]])?.filter { $0["kind"] as? String == "layout" && $0["custom"] as? Bool == true }
            if let id = layouts?.last?["id"] as? String {
                for t in tiles { _ = press("layout_assign", ["scene": scene, "slot": t.slot, "source": t.source]) }
                _ = press("preview:" + scene, [:]); _ = press("cut", [:])      // `layout:` switches the program scene
                _ = press("layout:" + id, [:])
            }
        }
    }

    // MARK: pictures and sound

    private func loadPictures(_ m: DemoStudioManifest) {
        for p in m.pictureSources() {
            let url = folder.appendingPathComponent(p.image)
            if let src = CGImageSourceCreateWithURL(url as CFURL, nil), let img = CGImageSourceCreateImageAtIndex(src, 0, nil) { pictures[p.id] = img }
            if let mo = p.motion { motions[p.id] = mo }
        }
    }

    private func loadBeds(_ m: DemoStudioManifest) {
        for b in m.audio {
            guard let f = try? AVAudioFile(forReading: folder.appendingPathComponent(b.path)),
                  let buf = AVAudioPCMBuffer(pcmFormat: f.processingFormat, frameCapacity: AVAudioFrameCount(f.length)), (try? f.read(into: buf)) != nil,
                  let ch = buf.floatChannelData?[0] else { continue }
            beds[b.id] = Array(UnsafeBufferPointer(start: ch, count: Int(buf.frameLength)))
        }
        for c in m.mixer { if let b = c.bed { channelBed[c.id] = b } }
    }

    /// One RGBA frame of a still with its slow drift, at a size the engine takes (1280 x 720).
    nonisolated static func frame(_ image: CGImage, motion: DemoStudioManifest.Motion?, at t: Double, width: Int = 1280, height: Int = 720) -> [UInt8] {
        var px = [UInt8](repeating: 0, count: width * height * 4)
        let tr = DemoMotion.transform(motion, at: t)
        px.withUnsafeMutableBytes { raw in
            guard let ctx = CGContext(data: raw.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue) else { return }
            let w = Double(width) * tr.scale, h = Double(height) * tr.scale
            ctx.interpolationQuality = .high
            ctx.draw(image, in: CGRect(x: (Double(width) - w) / 2 + tr.dx * Double(width), y: (Double(height) - h) / 2 + tr.dy * Double(height), width: w, height: h))
        }
        return px
    }

    func startFeeding() {
        task?.cancel()
        let pics = pictures, mo = motions, scenePic = scenePicture, host = host
        task = Task.detached(priority: .utility) {
            let t0 = Date(); var tick = 0
            while !Task.isCancelled {
                let t = Date().timeIntervalSince(t0)
                // one rendering per picture and tick, at the canvas's size; a single-picture scene gets the same bytes
                var rendered: [String: [UInt8]] = [:]
                for (id, img) in pics { rendered[id] = Self.frame(img, motion: mo[id], at: t, width: Self.pushWidth, height: Self.pushHeight) }
                for (id, px) in rendered { _ = host.pushFrame(source: id, width: Self.pushWidth, height: Self.pushHeight, rgba: Data(px)) }
                for (sceneID, picID) in scenePic {
                    guard let px = rendered[picID] else { continue }
                    _ = host.pushFrame(source: sceneID, width: Self.pushWidth, height: Self.pushHeight, rgba: Data(px))
                }
                tick += 1
                try? await Task.sleep(nanoseconds: 100_000_000)
            }
        }
    }

    func stop() { task?.cancel(); task = nil }

    /// Remove the samples: the engine takes out every sample item and nothing else (`project_samples {on: false}`; with no
    /// scene of the person's own left it leaves one empty scene), and remembers that they are not wanted.
    func clear() {
        stop()
        lastRefusals = []
        let r = press("project_samples", ["on": false])
        importedClips = [:]
        // a refusal (on air) leaves the samples in place, so they are not marked as removed
        if r?["ok"] as? Bool == true { defaults.set(true, forKey: Self.clearedKey) }
    }
}
