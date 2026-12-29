import SwiftUI
import AVFoundation
import Combine
import SnapEyeKit

/// What the recording viewer knows and does (design/RECORDING-VIEWER.md). The view below only draws it.
@MainActor
final class RecordingViewerModel: ObservableObject {
    enum Problem: Equatable { case cannotPlay, empty, gone }
    enum Busy: Equatable { case frame, marked, photos, trim, share, delete }
    struct Note: Equatable {
        var id = UUID()
        var text: String
        /// The note offers Open Settings (Photos access is off) and stays until dismissed.
        var settings = false
    }
    /// The delete question, bound to the file it was asked about (never to a place in a list).
    struct DeleteQuestion: Identifiable, Equatable {
        let id = UUID()
        let stamp: RecordingLibrary.Stamp?
        let message: String
    }

    let recording: ScreenRecording
    private let capture: CaptureModel
    private let close: () -> Void
    let player = AVPlayer()
    /// Under UI test: notes stay until replaced, and the time's value is exact, so a test never races a timer or a rounding.
    let uiTest = ProcessInfo.processInfo.arguments.contains("-SNAPEYE_UITEST")

    @Published private(set) var loaded = false
    @Published private(set) var problem: Problem?
    @Published private(set) var duration = 0.0
    @Published private(set) var position = 0.0
    @Published private(set) var playing = false
    @Published private(set) var marks: [Double] = []
    /// Not nil in Trim mode.
    @Published private(set) var trim: RecordingViewer.Trim?
    /// The handle the frame-step buttons move.
    @Published private(set) var activeHandle = RecordingViewer.Handle.start
    @Published private(set) var busy: Busy?
    @Published var note: Note?
    @Published private(set) var chromeHidden = false
    @Published private(set) var tiles: [UIImage?] = []
    /// Width over height of the recording as it is shown.
    @Published private(set) var aspect: CGFloat = 9.0 / 16.0
    @Published var question: DeleteQuestion?
    /// Where the last Play began (UI tests read it: the first Play after opening must begin at 0).
    @Published private(set) var playedFrom: Double?

    private(set) var frame = 1.0 / 30
    private var asset: AVURLAsset?
    private var posterTime = 0.0
    /// True until the playhead is first moved by hand: the first Play then starts at 0:00, not at the poster moment.
    private var untouched = true
    private var positionBeforeTrim = 0.0
    private var timeObserver: Any?
    private var watching: Set<AnyCancellable> = []
    private var pendingSeek: Double?
    private var seekInFlight = false
    private var stripTask: Task<Void, Never>?
    private var wantedTiles = 0
    private var noteTask: Task<Void, Never>?
    private var savedSound: (AVAudioSession.Category, AVAudioSession.Mode, AVAudioSession.CategoryOptions)?
    private var closed = false

    init(recording: ScreenRecording, capture: CaptureModel, close: @escaping () -> Void) {
        self.recording = recording; self.capture = capture; self.close = close
        // A mirrored or external screen would otherwise take the picture and leave this one black.
        player.allowsExternalPlayback = false
        player.actionAtItemEnd = .pause
    }

    var ready: Bool { loaded && problem == nil }
    var markUnderPlayhead: Int? { playing ? nil : RecordingViewer.markIndex(at: position, marks: marks, within: frame) }
    var canHideChrome: Bool {
        trim == nil && busy == nil && problem == nil && question == nil && !UIAccessibility.isVoiceOverRunning && !UIAccessibility.isSwitchControlRunning
    }

    // MARK: Opening and closing

    /// Reads the recording and shows its poster moment. Nothing here waits on the main thread: the file is looked at, its
    /// tracks loaded and its poster made elsewhere, and the player is given the item when they are known.
    func load() async {
        let url = recording.url
        let exists = await Task.detached { FileManager.default.fileExists(atPath: url.path) }.value
        guard exists else { fail(.gone, "the file is not there"); return }
        await prepareSound()
        let asset = AVURLAsset(url: url)
        var trackStart = 0.0
        do {
            let length = try await asset.load(.duration).seconds
            guard let track = try await asset.loadTracks(withMediaType: .video).first else { fail(.cannotPlay, "no picture track"); return }
            let (size, turn, rate, range) = try await track.load(.naturalSize, .preferredTransform, .nominalFrameRate, .timeRange)
            guard length.isFinite, length >= 0.1 else { fail(.empty, "length \(length)"); return }
            let shown = size.applying(turn)
            if abs(shown.width) > 0, abs(shown.height) > 0 { aspect = abs(shown.width) / abs(shown.height) }
            frame = RecordingViewer.frameDuration(nominalFrameRate: Double(rate))
            duration = length
            trackStart = range.start.seconds
        } catch { fail(.cannotPlay, RecordingViewer.diaryText(for: error)); return }
        guard !closed else { return }
        self.asset = asset
        var item = AVPlayerItem(asset: asset)
        watch(item)
        player.replaceCurrentItem(with: item)
        async let made = RecordingThumbs.shared.poster(for: url, priority: .userInitiated)
        var playable = await becomesReady(item, within: 5)
        if !playable, !closed, problem == nil, item.status == .unknown, let silent = await Self.pictureOnly(asset) {
            // A safeguard: the player has not started within 5 s. The picture alone needs no sound output, and a recording
            // is looked at far more than it is listened to. (Not seen to trigger in CI; the diary line says when it does.)
            ViewerDiary.note("the player was not ready after 5 s (\(Self.state(of: item, in: player))); showing the picture without its sound")
            item = silent
            watch(item)
            player.replaceCurrentItem(with: item)
            playable = await becomesReady(item, within: 15)
        }
        let poster = await made
        guard !closed, problem == nil else { return }
        guard playable else { fail(.cannotPlay, item.error.map(RecordingViewer.diaryText(for:)) ?? "the item never became ready (\(Self.state(of: item, in: player)))"); return }
        posterTime = min(poster?.time ?? 0, duration)
        if untouched { position = posterTime }
        // One exact seek, so a picture is always drawn before Play is pressed.
        await player.seek(to: CMTime(seconds: position, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        guard !closed else { return }
        loaded = true
        // Opened to watch: it plays by itself (a still frame read as "nothing loaded"). UI tests open on the poster and press Play themselves.
        if !uiTest, problem == nil { togglePlay() }
        // For the owner's next real recording: was the black preview the recording's own first frame?
        ViewerDiary.note(String(format: "open: first frame luma %.3f, poster %.3f s, video track starts %.3f s, length %.3f s, %.0f fps, shape %.3f",
                                poster?.firstLuma ?? -1, posterTime, trackStart, duration, 1 / frame, Double(aspect)))
        startTiles()
    }

    /// Waits until the player can show `item`: false when it cannot, when it has not managed to in time, or when the viewer closed.
    private func becomesReady(_ item: AVPlayerItem, within seconds: Double) async -> Bool {
        let end = Date().addingTimeInterval(seconds)
        while item.status == .unknown, Date() < end, !closed { try? await Task.sleep(for: .milliseconds(40)) }
        return item.status == .readyToPlay
    }

    /// The recording's picture track by itself, at the same times and the same way up.
    private static func pictureOnly(_ asset: AVAsset) async -> AVPlayerItem? {
        guard let track = try? await asset.loadTracks(withMediaType: .video).first,
              let (range, turn) = try? await track.load(.timeRange, .preferredTransform) else { return nil }
        let picture = AVMutableComposition()
        guard let into = picture.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid) else { return nil }
        do { try into.insertTimeRange(range, of: track, at: range.start) } catch { return nil }
        into.preferredTransform = turn
        return AVPlayerItem(asset: picture)
    }

    /// What the player says about itself, for the diary.
    private static func state(of item: AVPlayerItem, in player: AVPlayer) -> String {
        let session = AVAudioSession.sharedInstance()
        return "item \(item.status.rawValue), player \(player.status.rawValue), control \(player.timeControlStatus.rawValue), waiting \(player.reasonForWaitingToPlay?.rawValue ?? "-"), "
            + "error \((item.error ?? player.error).map(RecordingViewer.diaryText(for:)) ?? "-"), tracks \(item.tracks.count), "
            + "session \(session.category.rawValue) outputs \(session.currentRoute.outputs.count)"
    }

    private func fail(_ problem: Problem, _ why: String) {
        ViewerDiary.note("cannot show the recording (\(problem)): \(why)")
        player.replaceCurrentItem(with: nil)
        self.problem = problem; loaded = true; chromeHidden = false
    }

    private func watch(_ item: AVPlayerItem) {
        watching.removeAll()
        if let timeObserver { player.removeTimeObserver(timeObserver) }
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 30), queue: .main) { [weak self] t in
            MainActor.assumeIsolated { self?.tick(t.seconds) }
        }
        player.publisher(for: \.rate).receive(on: DispatchQueue.main).sink { [weak self] rate in self?.playing = rate != 0 }.store(in: &watching)
        item.publisher(for: \.status).receive(on: DispatchQueue.main).sink { [weak self] status in
            guard let self, status == .failed, self.busy != .delete else { return }
            self.fail(.cannotPlay, item.error.map(RecordingViewer.diaryText(for:)) ?? "the item failed")
        }.store(in: &watching)
        let center = NotificationCenter.default
        center.publisher(for: AVPlayerItem.didPlayToEndTimeNotification, object: item).receive(on: DispatchQueue.main).sink { [weak self] _ in
            guard let self else { return }
            self.position = self.trim?.end ?? self.duration
        }.store(in: &watching)
        // A call, an alarm, headphones pulled out: playback stops and stays stopped.
        center.publisher(for: AVAudioSession.interruptionNotification).receive(on: DispatchQueue.main).sink { [weak self] n in
            if (n.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt) == AVAudioSession.InterruptionType.began.rawValue { self?.player.pause() }
        }.store(in: &watching)
        center.publisher(for: AVAudioSession.routeChangeNotification).receive(on: DispatchQueue.main).sink { [weak self] n in
            if (n.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt) == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue { self?.player.pause() }
        }.store(in: &watching)
    }

    private func tick(_ t: Double) {
        guard player.rate != 0, t.isFinite, !seekInFlight else { return }
        position = min(max(t, 0), duration)
        if let trim, t >= trim.end { player.pause(); seek(trim.end) }
    }

    /// Sound plays even with the ring switch off. When the Studio (or the camera link) has the shared session set for playing
    /// and recording at once it may be recording or live: the viewer learns that from the session's own category and then
    /// plays through the session as it is, changing nothing.
    private func prepareSound() async {
        let session = AVAudioSession.sharedInstance()
        guard savedSound == nil, session.category != .playAndRecord else { return }
        savedSound = (session.category, session.mode, session.categoryOptions)
        await Task.detached { try? session.setCategory(.playback, mode: .moviePlayback) }.value
    }

    func pause() { player.pause() }

    /// The viewer is going away: stop everything that reads the file, and give the sound session back as it was found.
    func shutDown() {
        guard !closed else { return }
        closed = true
        player.pause()
        stripTask?.cancel(); noteTask?.cancel()
        if let timeObserver { player.removeTimeObserver(timeObserver) }
        timeObserver = nil
        watching.removeAll()
        player.replaceCurrentItem(with: nil)
        if let saved = savedSound {
            savedSound = nil
            let session = AVAudioSession.sharedInstance()
            Task.detached { if session.category == .playback { try? session.setCategory(saved.0, mode: saved.1, options: saved.2) } }
        }
    }

    func done() {
        let gone = problem == .gone
        shutDown(); close()
        if gone { capture.refresh() }
    }

    // MARK: Playing and seeking

    func togglePlay() {
        guard ready else { return }
        if playing { player.pause(); return }
        var from = position
        if let trim {
            if from >= trim.end - frame / 2 || from < trim.start { from = trim.start }
        } else if untouched {
            // Opened on the poster moment and not touched since: Play shows the recording from its beginning.
            from = 0
        } else if from >= duration - frame / 2 {
            from = 0
        }
        untouched = false
        pendingSeek = nil
        position = from
        playedFrom = from
        player.seek(to: CMTime(seconds: from, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        player.play()
    }

    /// Exact seeks that chase the finger: a new one is only sent when the last has landed, and the last place asked for is
    /// always the one that is shown in the end.
    private func seek(_ t: Double) {
        position = min(max(t, 0), duration)
        pendingSeek = position
        if !seekInFlight { chase() }
    }

    private func chase() {
        guard let t = pendingSeek, !closed else { return }
        pendingSeek = nil; seekInFlight = true
        player.seek(to: CMTime(seconds: t, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.seekInFlight = false
                self.chase()
            }
        }
    }

    func beginScrub() { player.pause(); untouched = false }
    func scrub(to t: Double) { guard ready else { return }; seek(t) }

    func jump(toMark i: Int) {
        guard ready, marks.indices.contains(i) else { return }
        player.pause(); untouched = false
        seek(marks[i])
    }

    /// The scrubber's adjust action for assistive tools: one second, or one frame in a recording under ten seconds.
    func adjustPosition(_ direction: Int) {
        guard ready else { return }
        player.pause(); untouched = false
        seek((trim?.clamp ?? { $0 })(position + Double(direction) * (duration < 10 ? frame : 1)))
    }

    /// One frame back or forward. Screen recordings have no steady frame rate (a still screen delivers no frames), so the
    /// player steps to the neighbouring frame itself and the time is read back. In Trim mode the buttons nudge the handle
    /// last touched instead: on a long recording a point of the strip is many seconds.
    func step(_ frames: Int) {
        guard ready else { return }
        player.pause(); untouched = false
        if trim != nil { nudge(activeHandle, frames: frames); return }
        guard let item = player.currentItem, !seekInFlight, frames > 0 ? item.canStepForward : item.canStepBackward else {
            seek(RecordingViewer.step(from: position, frames: frames, frameDuration: frame, duration: duration)); return
        }
        item.step(byCount: frames)
        readBack(item)
        Task { [weak self] in try? await Task.sleep(for: .milliseconds(120)); self?.readBack(item) }
    }

    private func readBack(_ item: AVPlayerItem) {
        let t = item.currentTime().seconds
        if t.isFinite, !seekInFlight, !playing, player.currentItem === item { position = min(max(t, 0), duration) }
    }

    // MARK: Marks

    /// Adds a mark at the playhead; on a mark (only judged while paused) it removes that mark. Never pauses playback.
    func toggleMark() {
        guard ready else { return }
        if let i = markUnderPlayhead {
            marks = RecordingViewer.removeMark(at: i, from: marks)
            say(tr("Mark removed"))
            return
        }
        let live = player.currentTime().seconds
        let t = playing && live.isFinite ? min(max(live, 0), duration) : position
        let before = marks.count
        marks = RecordingViewer.addMark(t, to: marks, frameDuration: frame)
        if marks.count > before { say(trf("Marked %@", RecordingViewer.clock(t))) }
    }

    // MARK: Trim

    func enterTrim() {
        guard ready, busy == nil else { return }
        guard RecordingViewer.canTrim(duration: duration) else { say(tr("This recording is too short to trim.")); return }
        player.pause()
        positionBeforeTrim = position
        activeHandle = .start
        chromeHidden = false
        trim = RecordingViewer.Trim(duration: duration)
    }

    func cancelTrim() {
        guard busy == nil else { return }
        player.pause()
        trim = nil
        seek(positionBeforeTrim)
    }

    /// The playhead rides on the handle being moved and stays where it is let go, so the picture is the first or last one kept.
    func moveHandle(_ handle: RecordingViewer.Handle, to t: Double) {
        guard let now = trim, busy == nil else { return }
        activeHandle = handle
        let moved = now.moving(handle, to: t)
        trim = moved
        seek(moved.time(of: handle))
    }

    func nudge(_ handle: RecordingViewer.Handle, frames: Int) {
        guard let now = trim, busy == nil else { return }
        player.pause()
        activeHandle = handle
        let moved = now.nudging(handle, frames: frames, frameDuration: frame)
        trim = moved
        seek(moved.time(of: handle))
    }

    func saveTrim() async {
        guard let cut = trim, cut.isCut, busy == nil else { return }
        player.pause()
        busy = .trim; defer { busy = nil }
        do {
            let copy = try await RecordingTools.trimmedCopy(of: recording.url, from: cut.start, to: cut.end, library: CaptureModel.library, temporary: CaptureModel.trimWork)
            let length = await RecordingTools.duration(of: copy)
            trim = nil
            capture.refresh()
            say(trf("Saved a trimmed copy, %@ long. The original is kept.", RecordingViewer.clock(length, tenths: false)))
        } catch {
            ViewerDiary.note("trim failed: \(RecordingViewer.diaryText(for: error))")
            say(tr("The trimmed copy could not be saved. The original is unchanged."))
        }
    }

    // MARK: Saving and sharing

    func saveFrame() async { await saveFrames([position], as: .frame) }
    func saveMarked() async { await saveFrames(marks, as: .marked) }

    private func saveFrames(_ times: [Double], as kind: Busy) async {
        guard ready, busy == nil, !times.isEmpty else { return }
        busy = kind; defer { busy = nil }
        do {
            var saved = 0
            for t in times {
                let image = try await RecordingTools.still(from: recording.url, at: t)
                guard await Photos.savePhoto(UIImage(cgImage: image)) else { break }
                saved += 1
            }
            if saved == times.count { say(saved == 1 ? tr("Saved 1 frame to Photos.") : trf("Saved %lld frames to Photos.", saved)) }
            else { say(tr("Photos access is off, so the frames couldn't be saved."), settings: true) }
        } catch {
            ViewerDiary.note("a frame could not be read: \(RecordingViewer.diaryText(for: error))")
            say(tr("That frame could not be saved."))
        }
    }

    func saveToPhotos() async {
        guard ready, busy == nil else { return }
        busy = .photos; defer { busy = nil }
        if await Photos.saveVideo(recording.url) { say(tr("Saved the recording to Photos.")) }
        else { say(tr("Photos access is off, so the recording couldn't be saved."), settings: true) }
    }

    func shareRecording(from anchor: UIView?) {
        guard busy == nil, problem != .gone else { return }
        player.pause()
        let url = recording.url
        Task { await ViewerShare.present([url], from: anchor) }
    }

    /// The marked frames as PNG files, made when asked for (no save to Photos is needed first).
    func shareMarkedFrames(from anchor: UIView?) async {
        guard ready, busy == nil, !marks.isEmpty else { return }
        player.pause()
        busy = .share
        let url = recording.url, times = marks, base = recording.name
        let folder = RecordingViewer.stillsFolder(forFileName: recording.id, temporary: CaptureModel.stills)
        let files: [URL] = await Task.detached(priority: .userInitiated) {
            guard let images = try? await RecordingTools.stills(from: url, at: times) else { return [] }
            try? FileManager.default.removeItem(at: folder)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let names = RecordingTools.stillNames(base: base, count: images.count)
            var out: [URL] = []
            for (i, image) in images.enumerated() {
                let file = folder.appendingPathComponent(names[i])
                if let png = RecordingTools.png(image), (try? png.write(to: file)) != nil { out.append(file) }
            }
            return out
        }.value
        busy = nil
        if files.count == times.count { await ViewerShare.present(files, from: anchor) } else { say(tr("That frame could not be saved.")) }
    }

    // MARK: Delete

    /// Opens the question. The file's size and date are noted now and checked again before anything is removed.
    func askDelete() {
        guard busy == nil, loaded, problem != .gone, question == nil else { return }
        player.pause()
        let url = recording.url
        let message = recording.deleteMessage(length: duration > 0 ? duration : nil, marks: !marks.isEmpty)
        Task {
            let stamp = await Task.detached { RecordingLibrary.Stamp.of(url) }.value
            if busy == nil { chromeHidden = false; question = DeleteQuestion(stamp: stamp, message: message) }
        }
    }

    /// The question was answered with Delete. This only starts the work: the player lets go of the file, the file is removed
    /// off the main thread, and the viewer closes once the question itself has gone from the screen. The list is read again
    /// after the viewer is closed, so the viewer never draws a recording whose file is gone.
    func confirmDelete(_ asked: DeleteQuestion) {
        guard busy == nil else { return }
        busy = .delete
        question = nil
        Task {
            let began = Date()
            player.pause()
            stripTask?.cancel()
            pendingSeek = nil
            player.replaceCurrentItem(with: nil)
            let removed = await capture.delete(recording, expecting: asked.stamp)
            let rest = 0.5 - Date().timeIntervalSince(began)
            if rest > 0 { try? await Task.sleep(for: .seconds(rest)) }
            if removed {
                shutDown(); close()
                capture.refresh()
            } else {
                busy = nil
                capture.refresh()
                say(tr("The recording could not be deleted."))
                loaded = false
                await load()
            }
        }
    }

    // MARK: Chrome and notes

    func toggleChrome() {
        if chromeHidden { chromeHidden = false } else if canHideChrome { chromeHidden = true }
    }

    func say(_ text: String, settings: Bool = false) {
        noteTask?.cancel()
        note = Note(text: text, settings: settings)
        AccessibilityNotification.Announcement(text).post()
        guard !settings, !uiTest else { return }
        noteTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { self?.note = nil }
        }
    }

    func dismissNote() { noteTask?.cancel(); note = nil }

    // MARK: Filmstrip pictures

    /// The strip wants `count` tiles. A change of width only starts new work once the width has stood still for 0.3 s (a
    /// window being resized, a device being turned); the tiles already there stay, stretched, until the new ones are whole.
    func wantTiles(_ count: Int) {
        guard count > 0, count != wantedTiles else { return }
        wantedTiles = count
        if ready { startTiles() }
    }

    private func startTiles() {
        guard wantedTiles > 0, ready, let asset else { return }
        stripTask?.cancel()
        let count = wantedTiles, url = recording.url
        let times = RecordingViewer.tileTimes(duration: duration, count: count)
        let first = !tiles.contains { $0 != nil }
        if first { tiles = Array(repeating: nil, count: count) }
        stripTask = Task { [weak self] in
            if !first { try? await Task.sleep(for: .milliseconds(300)) }
            if Task.isCancelled { return }
            let fresh = FreshTiles(count: count)
            await RecordingThumbs.shared.strip(asset: asset, file: url, times: times) { i, image in
                fresh.images[i] = image
                if first, let self, self.tiles.count == count { self.tiles[i] = image }
            }
            if !Task.isCancelled, !first, let self { self.tiles = fresh.images }
        }
    }

    @MainActor private final class FreshTiles {
        var images: [UIImage?]
        init(count: Int) { images = Array(repeating: nil, count: count) }
    }
}

/// A finished screen recording, shown like the system's video viewer: the video fills the screen, a filmstrip scrubs and
/// trims, and one compact toolbar holds every action (share, mark, save a frame, trim, save to Photos, delete). Nothing
/// scrolls. The chrome floats over the video and a tap on the video shows or hides it.
struct RecordingPlayer: View {
    @StateObject private var model: RecordingViewerModel
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var phase
    @State private var shareAnchor = ShareAnchor.Box()

    init(recording: ScreenRecording, model: CaptureModel, close: @escaping () -> Void) {
        _model = StateObject(wrappedValue: RecordingViewerModel(recording: recording, capture: model, close: close))
    }

    private var scale: CGFloat { ViewerType.scale(typeSize) }
    /// The six short words under the toolbar's icons, in order. "Save frame" and "Save video" say what each one saves.
    private static let tools: [String] = [tr("Share"), tr("Mark"), tr("Save frame"), tr("Trim"), tr("Save video"), tr("Delete")]
    private var timeText: String { RecordingViewer.clock(model.position) + " / " + RecordingViewer.clock(model.duration) }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            // The video is laid out over the whole window, outside the safe area the chrome keeps to.
            picture
            GeometryReader { geo in
                let window = CGSize(width: geo.size.width + geo.safeAreaInsets.leading + geo.safeAreaInsets.trailing,
                                    height: geo.size.height + geo.safeAreaInsets.top + geo.safeAreaInsets.bottom)
                let insets = RecordingViewer.Insets(top: geo.safeAreaInsets.top, leading: geo.safeAreaInsets.leading, bottom: geo.safeAreaInsets.bottom, trailing: geo.safeAreaInsets.trailing)
                let (layout, wordScale) = fitted(window: window, insets: insets)
                chrome(layout, wordScale: wordScale)
                    .frame(width: geo.size.width, height: geo.size.height)
                    .onChange(of: tileCount(layout), initial: true) { _, count in model.wantTiles(count) }
            }
            // While the question is open nothing behind it takes a touch or a key.
            .disabled(model.question != nil)
            deleteQuestion
        }
        .studioDark()
        .preferredColorScheme(.dark)
        .statusBarHidden(model.chromeHidden)
        .persistentSystemOverlays(model.chromeHidden ? .hidden : .automatic)
        .task { await model.load() }
        .onChange(of: phase) { _, now in if now != .active { model.pause() } }
        .onDisappear { model.shutDown() }
    }

    /// The layout at this window, and the size the toolbar's words are drawn at. When the person's text size is too big for all
    /// six words to fit the row, the words are drawn at the standard size instead of being dropped (a word is never cut): only
    /// when even those do not fit does the row show its icons alone, and a long press then names each one large.
    private func fitted(window: CGSize, insets: RecordingViewer.Insets) -> (RecordingViewer.Layout, CGFloat) {
        func laid(_ wordScale: CGFloat) -> RecordingViewer.Layout {
            RecordingViewer.layout(window: window, safeArea: insets,
                                   labelWidths: Self.tools.map { ViewerType.width($0, size: 11 * wordScale, weight: .medium) }, timeWidth: timeWidth)
        }
        let grown = laid(scale)
        if grown.labels || scale <= 1 { return (grown, scale) }
        let plain = laid(1)
        return plain.labels ? (plain, 1) : (grown, scale)
    }

    // MARK: The delete question

    /// The question before a delete, drawn in the viewer's own dark glass with the teal default: which recording, what is lost and
    /// what is kept, that it cannot be undone. Cancel is the way out (also a touch beside the card, and Escape).
    @ViewBuilder private var deleteQuestion: some View {
        if let asked = model.question {
            let size = ViewerType.scale(typeSize, cap: .accessibility3)
            ZStack {
                StudioTheme.scrim.ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { model.question = nil }
                    .accessibilityHidden(true)
                VStack(spacing: StudioTheme.s2) {
                    VStack(spacing: StudioTheme.s1) {
                        Text(tr("Delete this recording?")).font(.system(size: 17 * size, weight: .semibold)).foregroundStyle(StudioTheme.text)
                            .accessibilityAddTraits(.isHeader).accessibilityIdentifier("player-delete-title")
                        Text(asked.message).font(.system(size: 13 * size)).foregroundStyle(StudioTheme.text)
                            .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("player-delete-message")
                    }
                    VStack(spacing: StudioTheme.s1) {
                        Button(tr("Cancel")) { model.question = nil }
                            .buttonStyle(StudioButtonStyle(.secondary, selected: true, height: 44, wide: true))
                            .keyboardShortcut(.cancelAction)
                            .accessibilityIdentifier("player-delete-cancel")
                        Button(tr("Delete recording")) { model.confirmDelete(asked) }
                            .buttonStyle(StudioButtonStyle(.destructive, height: 44, wide: true))
                            .accessibilityIdentifier("player-delete-confirm")
                    }
                }
                .padding(StudioTheme.s2)
                .frame(maxWidth: 340)
                .background(StudioTheme.surface, in: RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous).strokeBorder(StudioTheme.glassLine, lineWidth: 1))
                .padding(StudioTheme.s2)
                .accessibilityElement(children: .contain)
                .accessibilityAddTraits(.isModal)
                .accessibilityIdentifier("player-delete-question")
            }
            .transition(.opacity)
        }
    }

    /// The room the time takes in a compact window, where it shares the transport row.
    private var timeWidth: Double {
        let longest = RecordingViewer.clock(max(model.duration, 0))
        return ViewerType.width(longest + " / " + longest, size: 13 * scale, weight: .regular, digits: true) + 4
    }

    private func tileCount(_ layout: RecordingViewer.Layout) -> Int {
        RecordingViewer.tileCount(width: layout.stripWidth - 2 * RecordingViewer.timelineInset, height: layout.stripHeight, aspect: Double(model.aspect))
    }

    // MARK: The video, or why there is none

    @ViewBuilder private var picture: some View {
        if let problem = model.problem {
            unplayable(problem)
        } else {
            // The tap belongs to the black behind the video, which reaches every edge; the video layer takes no touches. The
            // reader that ignores the safe area makes the whole window this view's own frame, not only where it is drawn.
            GeometryReader { _ in
                ZStack { Color.black; PlayerSurface(player: model.player).allowsHitTesting(false) }
            }
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture { withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) { model.toggleChrome() } }
                .accessibilityElement()
                .accessibilityLabel(tr("Recording"))
                .accessibilityAddTraits(.isImage)
                .accessibilityAction(named: Text(model.chromeHidden ? tr("Show controls") : tr("Hide controls"))) { model.toggleChrome() }
                .accessibilityIdentifier("player-video")
        }
    }

    private func unplayable(_ problem: RecordingViewerModel.Problem) -> some View {
        let words: (icon: String, title: String, helper: String?)
        switch problem {
        case .cannotPlay: words = ("exclamationmark.triangle", tr("This recording cannot be played."), tr("The file may be damaged or unfinished. You can share it or delete it."))
        case .empty: words = ("film", tr("This recording is empty."), tr("It stopped before any picture was saved. You can delete it."))
        case .gone: words = ("questionmark.folder", tr("This recording is no longer on this device."), nil)
        }
        return VStack(spacing: StudioTheme.s1) {
            Image(systemName: words.icon).font(.system(size: 28)).foregroundStyle(StudioTheme.muted).accessibilityHidden(true)
            Text(words.title).font(.system(size: 17, weight: .semibold)).foregroundStyle(StudioTheme.text)
            if let helper = words.helper { Text(helper).font(.system(size: 13)).foregroundStyle(StudioTheme.muted) }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: 320).padding(StudioTheme.s2)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("player-unplayable")
    }

    // MARK: Chrome

    private func chrome(_ layout: RecordingViewer.Layout, wordScale: CGFloat) -> some View {
        VStack(spacing: StudioTheme.s1) {
            if !model.chromeHidden { topBar(layout).transition(.opacity) }
            if let note = model.note { noteView(note, layout).transition(.opacity) }
            Spacer(minLength: 0)
            if !model.chromeHidden, model.problem != .gone {
                if !model.marks.isEmpty, model.trim == nil, model.ready {
                    chip(layout).frame(width: layout.panelWidth, alignment: .trailing).transition(.opacity)
                }
                panel(layout, wordScale: wordScale).transition(.opacity)
            }
        }
        .padding(StudioTheme.s1)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: model.note?.id)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: model.trim != nil)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.15), value: model.question != nil)
    }

    private func topBar(_ layout: RecordingViewer.Layout) -> some View {
        let done = CGFloat(max(44, ViewerType.width(tr("Done"), size: 15 * scale, weight: .medium) + 2 * StudioTheme.s15))
        return ZStack {
            title(layout).padding(.horizontal, done + StudioTheme.s1)
            if model.trim == nil {
                HStack(spacing: 0) {
                    Button(tr("Done")) { model.done() }
                        .buttonStyle(ViewerTextButtonStyle(size: 15 * scale))
                        .keyboardShortcut(.cancelAction)
                        .accessibilityIdentifier("player-done")
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(.horizontal, StudioTheme.s0)
        .frame(maxWidth: CGFloat(layout.panelWidth), minHeight: CGFloat(layout.topBarHeight))
        .studioGlass(radius: StudioTheme.rLg)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("player-top-bar")
    }

    @ViewBuilder private func title(_ layout: RecordingViewer.Layout) -> some View {
        let name = model.trim == nil ? model.recording.title : tr("Trim")
        let facts = model.recording.dateAndLength(model.duration > 0 ? model.duration : nil)
        Group {
            if layout.titleLines == 1 {
                Text(name + " · " + facts).font(.system(size: 15 * scale, weight: .semibold)).monospacedDigit().foregroundStyle(StudioTheme.text)
                    .lineLimit(1).truncationMode(.middle).minimumScaleFactor(0.8)
            } else {
                VStack(spacing: 1) {
                    Text(name).font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(StudioTheme.text).lineLimit(1).truncationMode(.middle)
                    if scale > 1.25 {
                        // At a big text size the date and the length take a line each, so neither is cut short.
                        Text(model.recording.dateText).font(.system(size: 13 * scale)).monospacedDigit().foregroundStyle(StudioTheme.muted).lineLimit(1).minimumScaleFactor(0.55)
                        if model.duration > 0 {
                            Text(RecordingViewer.clock(model.duration, tenths: false)).font(.system(size: 13 * scale)).monospacedDigit().foregroundStyle(StudioTheme.muted).lineLimit(1)
                        }
                    } else {
                        Text(facts).font(.system(size: 13 * scale)).monospacedDigit().foregroundStyle(StudioTheme.muted).lineLimit(1).minimumScaleFactor(0.8)
                    }
                }
                .padding(.vertical, StudioTheme.s0)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name + ", " + facts)
        .accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("player-title")
    }

    private func noteView(_ note: RecordingViewerModel.Note, _ layout: RecordingViewer.Layout) -> some View {
        let size = 13 * (layout.compact ? scale : ViewerType.scale(typeSize, cap: .accessibility3))
        return HStack(spacing: StudioTheme.s1) {
            Text(note.text).font(.system(size: size)).foregroundStyle(StudioTheme.text)
                .lineLimit(layout.compact ? 2 : 6).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("player-note")
            if note.settings {
                Button(tr("Open Settings")) {
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                }
                .buttonStyle(StudioButtonStyle(.secondary, height: 32))
                .accessibilityIdentifier("player-note-settings")
            }
        }
        .padding(.horizontal, StudioTheme.s2).padding(.vertical, StudioTheme.s1)
        .frame(minHeight: 36)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous).strokeBorder(StudioTheme.glassLine, lineWidth: 1))
        .frame(maxWidth: 420)
        .contentShape(Rectangle())
        .onTapGesture { model.dismissNote() }
    }

    /// The one place marks become stills in bulk. It floats above the panel only while there are marks.
    private func chip(_ layout: RecordingViewer.Layout) -> some View {
        Button { Task { await model.saveMarked() } } label: {
            HStack(spacing: StudioTheme.s1) {
                if model.busy == .marked { ProgressView().controlSize(.small).tint(StudioTheme.text) }
                else { Image(systemName: "photo.on.rectangle").font(.system(size: 15, weight: .medium)) }
                Text(tr("Save all marked frames")).font(.system(size: 14 * scale, weight: .semibold)).lineLimit(1)
                Text(verbatim: "\(model.marks.count)").font(.system(size: 12 * scale, weight: .semibold)).monospacedDigit()
                    .foregroundStyle(StudioTheme.accent)
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(StudioTheme.accentSoft, in: Capsule())
            }
            .foregroundStyle(StudioTheme.text)
            .padding(.horizontal, StudioTheme.s15)
            .frame(minHeight: 36)
            .studioGlassCapsule()
            .contentShape(Capsule())
            .opacity(model.busy == nil ? 1 : StudioTheme.disabledOpacity)
        }
        .buttonStyle(.plain)
        .disabled(model.busy != nil)
        .accessibilityLabel(tr("Save all marked frames"))
        .accessibilityValue(Text(verbatim: "\(model.marks.count)"))
        .accessibilityIdentifier("player-save-marked")
    }

    // MARK: The bottom panel

    private func panel(_ layout: RecordingViewer.Layout, wordScale: CGFloat) -> some View {
        VStack(spacing: StudioTheme.s1) {
            if model.problem != nil {
                // A recording that cannot be shown has no strip, no play button and no time: the panel keeps only what still works.
                brokenToolbar(layout, wordScale: wordScale)
            } else if layout.compact {
                HStack(spacing: StudioTheme.s1) {
                    playButton; stepButton(-1)
                    ViewerFilmstrip(model: model, width: CGFloat(layout.stripWidth), height: CGFloat(layout.stripHeight))
                    stepButton(1)
                    readout(compact: true).frame(width: CGFloat(timeWidth), alignment: .trailing)
                }
            } else {
                HStack(spacing: StudioTheme.s1) {
                    stepButton(-1)
                    Spacer(minLength: 0)
                    readout(compact: false)
                    Spacer(minLength: 0)
                    stepButton(1)
                }
                .frame(minHeight: CGFloat(layout.timeRowHeight))
                HStack(spacing: StudioTheme.s1) {
                    playButton
                    ViewerFilmstrip(model: model, width: CGFloat(layout.stripWidth), height: CGFloat(layout.stripHeight))
                }
            }
            if model.problem != nil { EmptyView() } else if model.trim != nil { trimRow(layout) } else { toolbar(layout, wordScale: wordScale) }
        }
        .padding(StudioTheme.s1)
        .frame(width: CGFloat(layout.panelWidth))
        .studioGlass(radius: StudioTheme.rLg)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("player-bottom-panel")
    }

    /// The position and the length; in Trim mode, how much the copy keeps.
    @ViewBuilder private func readout(compact: Bool) -> some View {
        if let trim = model.trim {
            let kept = RecordingViewer.clock(trim.length), whole = RecordingViewer.clock(trim.duration)
            VStack(spacing: 1) {
                Text(compact ? trf("%@ of %@", kept, whole) : trf("Keeps %@ of %@", kept, whole))
                    .font(.system(size: 13 * scale)).monospacedDigit().foregroundStyle(StudioTheme.text).lineLimit(1).minimumScaleFactor(0.7)
                    .accessibilityLabel(trf("Keeps %@ of %@", kept, whole))
                    .accessibilityValue(model.uiTest ? String(format: "%.3f %.3f %.3f", trim.start, trim.end, model.position) : "")
                    .accessibilityIdentifier("player-trim-length")
                // The one place the screen says the original is safe. (In a short window the same words sit in the row below.)
                if !compact { originalIsKept(size: 12 * scale) }
            }
        } else {
            Text(timeText).font(.system(size: 13 * scale)).monospacedDigit().foregroundStyle(StudioTheme.text).lineLimit(1).minimumScaleFactor(0.7)
                .accessibilityLabel(trf("%@ of %@", RecordingViewer.clock(model.position), RecordingViewer.clock(model.duration)))
                .accessibilityValue(model.uiTest ? String(format: "%.3f", model.position) : "")
                .accessibilityIdentifier("player-time")
        }
    }

    private func originalIsKept(size: CGFloat) -> some View {
        Text(tr("The original is kept.")).font(.system(size: size)).foregroundStyle(StudioTheme.muted)
            .lineLimit(2).multilineTextAlignment(.center).minimumScaleFactor(0.8)
            .accessibilityIdentifier("player-trim-original")
    }

    private var playButton: some View {
        Button { model.togglePlay() } label: { Image(systemName: model.playing ? "pause.fill" : "play.fill").font(.system(size: 18, weight: .medium)) }
            .buttonStyle(StudioIconButtonStyle())
            .foregroundStyle(StudioTheme.text)
            .keyboardShortcut(.space, modifiers: [])
            .disabled(!model.ready)
            .accessibilityLabel(model.playing ? tr("Pause") : tr("Play"))
            .accessibilityValue(model.uiTest ? String(format: "%.3f", model.playedFrom ?? -1) : "")
            .accessibilityIdentifier("player-play")
    }

    private func stepButton(_ frames: Int) -> some View {
        Button { model.step(frames) } label: { Image(systemName: frames < 0 ? "backward.frame.fill" : "forward.frame.fill").font(.system(size: 16, weight: .medium)) }
            .buttonStyle(StudioIconButtonStyle())
            .buttonRepeatBehavior(.enabled)
            .keyboardShortcut(frames < 0 ? .leftArrow : .rightArrow, modifiers: [])
            .disabled(!model.ready)
            .accessibilityLabel(frames < 0 ? tr("Back one frame") : tr("Forward one frame"))
            .accessibilityIdentifier(frames < 0 ? "player-frame-back" : "player-frame-forward")
    }

    // MARK: The toolbar

    private func toolbar(_ layout: RecordingViewer.Layout, wordScale: CGFloat) -> some View {
        let w = layout.buttonWidths.map { CGFloat($0) }, busy = model.busy != nil, playable = model.ready
        let onMark = model.markUnderPlayhead != nil
        return HStack(spacing: 0) {
            shareButton(layout, wordScale: wordScale, width: w[0]).frame(width: w[0])
            tool(1, layout, wordScale: wordScale, icon: "mappin.and.ellipse", label: onMark ? tr("Remove mark") : tr("Mark this moment"), id: "player-mark", selected: onMark, enabled: playable) { model.toggleMark() }
            tool(2, layout, wordScale: wordScale, icon: "camera.viewfinder", label: tr("Save this frame"), id: "player-save-frame", running: model.busy == .frame, enabled: playable && !busy) { Task { await model.saveFrame() } }
            tool(3, layout, wordScale: wordScale, icon: "scissors", label: tr("Trim"), id: "player-trim", running: model.busy == .trim, enabled: playable && !busy) { model.enterTrim() }
            tool(4, layout, wordScale: wordScale, icon: "tray.and.arrow.down", label: tr("Save recording to Photos"), id: "player-save-photos", running: model.busy == .photos, enabled: playable && !busy) { Task { await model.saveToPhotos() } }
            // Delete stands apart: a hairline and a gap, so a slip beside it does not open the question.
            HStack(spacing: StudioTheme.s1) {
                Rectangle().fill(StudioTheme.line).frame(width: 1, height: CGFloat(layout.toolbarHeight) - 20).accessibilityHidden(true)
                tool(5, layout, wordScale: wordScale, icon: "trash", label: tr("Delete recording"), id: "player-delete", destructive: true, running: model.busy == .delete, enabled: model.loaded && !busy, width: w[5] - CGFloat(RecordingViewer.deleteGap), shortcut: KeyboardShortcut(.delete, modifiers: [])) { model.askDelete() }
            }
            .padding(.leading, StudioTheme.s1)
        }
        .frame(width: CGFloat(layout.toolbarWidth), height: CGFloat(layout.toolbarHeight))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("player-toolbar")
    }

    private func toolLabel(_ index: Int, _ layout: RecordingViewer.Layout, wordScale: CGFloat, icon: String, running: Bool = false) -> ViewerToolLabel {
        ViewerToolLabel(title: Self.tools[index], icon: icon, showsTitle: layout.labels, sideBySide: layout.compact, busy: running, fontSize: 11 * wordScale)
    }

    private func tool(_ index: Int, _ layout: RecordingViewer.Layout, wordScale: CGFloat, icon: String, label: String, id: String, destructive: Bool = false, selected: Bool = false,
                      running: Bool = false, enabled: Bool, width: CGFloat? = nil, shortcut: KeyboardShortcut? = nil, action: @escaping () -> Void) -> some View {
        Button(action: action) { toolLabel(index, layout, wordScale: wordScale, icon: icon, running: running) }
            .buttonStyle(ViewerToolStyle(destructive: destructive, selected: selected))
            .keyboardShortcut(shortcut)
            .disabled(!enabled)
            .frame(width: width ?? CGFloat(layout.buttonWidths[index]), height: CGFloat(layout.toolbarHeight))
            .accessibilityLabel(label)
            .accessibilityAddTraits(selected ? .isSelected : [])
            .accessibilityShowsLargeContentViewer { Label(Self.tools[index], systemImage: icon) }
            .accessibilityIdentifier(id)
    }

    /// Share is always a menu of the same two items; "Share marked frames" waits, dimmed, until there is a mark.
    private func shareButton(_ layout: RecordingViewer.Layout, wordScale: CGFloat, width: CGFloat) -> some View {
        let enabled = model.loaded && model.busy == nil && model.problem != .empty
        return StudioStableMenu(label: tr("Share"), id: "player-share", items: [
            StudioMenuItem("Share recording", systemImage: "film", enabled: enabled) { model.shareRecording(from: shareAnchor.view) },
            StudioMenuItem("Share marked frames", systemImage: "photo.on.rectangle", enabled: enabled && model.ready && !model.marks.isEmpty) { Task { await model.shareMarkedFrames(from: shareAnchor.view) } },
        ]) {
            toolLabel(0, layout, wordScale: wordScale, icon: "square.and.arrow.up", running: model.busy == .share)
                .foregroundStyle(StudioTheme.text)
                .frame(width: width, height: CGFloat(layout.toolbarHeight))
                .background { ShareAnchor(box: shareAnchor) }
        }
        .opacity(enabled ? 1 : StudioTheme.disabledOpacity)
        .allowsHitTesting(enabled)
    }

    /// What is left of the toolbar for a recording that cannot be shown: Share (it may still be copied out) and Delete.
    private func brokenToolbar(_ layout: RecordingViewer.Layout, wordScale: CGFloat) -> some View {
        let each = (CGFloat(layout.toolbarWidth) - CGFloat(RecordingViewer.deleteGap)) / 2
        return HStack(spacing: 0) {
            shareButton(layout, wordScale: wordScale, width: each).frame(width: each)
            HStack(spacing: StudioTheme.s1) {
                Rectangle().fill(StudioTheme.line).frame(width: 1, height: CGFloat(layout.toolbarHeight) - 20).accessibilityHidden(true)
                tool(5, layout, wordScale: wordScale, icon: "trash", label: tr("Delete recording"), id: "player-delete", destructive: true, running: model.busy == .delete, enabled: model.loaded && model.busy == nil, width: each, shortcut: KeyboardShortcut(.delete, modifiers: [])) { model.askDelete() }
            }
            .padding(.leading, StudioTheme.s1)
        }
        .frame(width: CGFloat(layout.toolbarWidth), height: CGFloat(layout.toolbarHeight))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("player-toolbar")
    }

    /// Trim mode's own row: leave, or save the copy (the one filled button the viewer ever shows).
    private func trimRow(_ layout: RecordingViewer.Layout) -> some View {
        let saving = model.busy == .trim
        return HStack(spacing: StudioTheme.s1) {
            Button(tr("Cancel")) { model.cancelTrim() }
                .buttonStyle(ViewerTextButtonStyle(size: 15 * scale))
                .keyboardShortcut(.cancelAction)
                .disabled(saving)
                .accessibilityIdentifier("player-trim-cancel")
            Spacer(minLength: 0)
            // In a short window the length row is folded into the strip's row, so the sentence has the room here.
            if layout.compact { originalIsKept(size: 13 * scale); Spacer(minLength: 0) }
            Button { Task { await model.saveTrim() } } label: {
                HStack(spacing: StudioTheme.s1) {
                    if saving { ProgressView().controlSize(.small).tint(StudioTheme.onAccent) }
                    Text(saving ? tr("Saving…") : tr("Save trimmed copy"))
                }
            }
            .buttonStyle(StudioButtonStyle(.primary, height: 44))
            .disabled(saving || !(model.trim?.isCut ?? false))
            .accessibilityIdentifier("player-trim-save")
        }
        .frame(width: CGFloat(layout.toolbarWidth), height: CGFloat(layout.toolbarHeight))
    }
}
