import SwiftUI
import AVFoundation
import UIKit
import os
import SnapEyeKit

// The pieces of the recording viewer (design/RECORDING-VIEWER.md): the bare video surface, the filmstrip with its ticks and
// trim handles, the toolbar buttons, the pictures (list posters and filmstrip tiles) and the words a recording is called by.
// The screen itself is RecordingPlayer.swift; the arithmetic is SnapEyeKit's `RecordingViewer`.

// MARK: Words

extension ScreenRecording {
    /// What the recording is called on screen: never SnapEye's own long file name.
    var title: String {
        switch RecordingViewer.title(forName: name) {
        case .screenRecording: return tr("Screen recording")
        case .trimmedCopy: return tr("Trimmed copy")
        case .other(let own): return own
        }
    }
    var dateText: String { date.formatted(date: .abbreviated, time: .shortened) }
    /// "5 Dec 2026 at 3:14 PM · 0:42": the length tells apart recordings made in the same minute.
    func dateAndLength(_ seconds: Double?) -> String {
        guard let seconds, seconds > 0 else { return dateText }
        return dateText + " · " + RecordingViewer.clock(seconds, tenths: false)
    }

    /// The delete question's text: which recording, what is kept, and that it cannot be undone. Quotation marks only around a
    /// name a person gave the file themselves.
    func deleteMessage(length: Double?, marks: Bool) -> String {
        // When it was made and how long it is: two made in one minute differ by length.
        var when = dateText
        if let length, length > 0 { when += " (" + RecordingViewer.clock(length, tenths: false) + ")" }
        let what: String
        switch RecordingViewer.title(forName: name) {
        case .other(let own): what = "“" + own + "”"
        case .screenRecording: what = trf("The screen recording from %@", when)
        case .trimmedCopy: what = trf("The trimmed copy from %@", when)
        }
        var text = trf("%@ will be removed from this device. Stills and copies you saved to Photos, and trimmed copies, are kept. This cannot be undone.", what)
        // Languages that end a sentence with a full-width stop take no space after it.
        if marks { text += (text.hasSuffix("。") ? "" : " ") + tr("Marks you have not saved as stills are lost too.") }
        return text
    }
}

/// The viewer's own diary lines. They carry numbers and the domain and code of an error only (never a file name, and never
/// the system's own wording of an error, which names the file), go to the system log on a device and to the app's diary
/// file under UI test.
enum ViewerDiary {
    private static let log = Logger(subsystem: "com.blainemiller.snapeye", category: "viewer")
    static func note(_ text: String) {
        log.notice("\(text, privacy: .public)")
        ReaderTrace.note("viewer: " + text)
    }
}

// MARK: Text size

enum ViewerType {
    /// How much the chrome's text grows with the person's text size. The bars stop at the first accessibility size, so they
    /// always fit their place; nothing in the viewer scrolls.
    static func scale(_ size: DynamicTypeSize, cap: DynamicTypeSize = .accessibility1) -> CGFloat {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(min(size, cap)))
        return UIFontMetrics(forTextStyle: .footnote).scaledValue(for: 100, compatibleWith: traits) / 100
    }
    /// The width `text` takes on one line at this size.
    static func width(_ text: String, size: CGFloat, weight: UIFont.Weight = .regular, digits: Bool = false) -> Double {
        let font = digits ? UIFont.monospacedDigitSystemFont(ofSize: size, weight: weight) : UIFont.systemFont(ofSize: size, weight: weight)
        return Double((text as NSString).size(withAttributes: [.font: font]).width.rounded(.up))
    }
}

// MARK: The video

/// The recording itself: a bare player layer at aspect fit. It brings no controls of its own (the system's player view does,
/// which doubled play and scrub).
struct PlayerSurface: UIViewRepresentable {
    final class LayerView: UIView {
        override class var layerClass: AnyClass { AVPlayerLayer.self }
        var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    }
    let player: AVPlayer
    func makeUIView(context: Context) -> LayerView {
        let view = LayerView()
        view.backgroundColor = .black
        view.isUserInteractionEnabled = false
        view.playerLayer.videoGravity = .resizeAspect
        view.playerLayer.player = player
        return view
    }
    func updateUIView(_ view: LayerView, context: Context) { if view.playerLayer.player !== player { view.playerLayer.player = player } }
}

/// A place in the view tree the system's share sheet can point at: on a wide screen the sheet is a popover and must be told
/// where it comes from.
struct ShareAnchor: UIViewRepresentable {
    final class Box { weak var view: UIView? }
    let box: Box
    func makeUIView(context: Context) -> UIView {
        let view = UIView(); view.isUserInteractionEnabled = false; view.backgroundColor = .clear
        box.view = view
        return view
    }
    func updateUIView(_ view: UIView, context: Context) { box.view = view }
}

enum ViewerShare {
    /// Opens the system's share sheet for `items` over whatever is on top, pointing at `anchor`.
    @MainActor
    static func present(_ items: [URL], from anchor: UIView?) async {
        guard !items.isEmpty else { return }
        let window = anchor?.window ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first(where: \.isKeyWindow)
        // The menu the choice was made in may still be closing: wait for it rather than present over it.
        for _ in 0..<30 {
            guard var top = window?.rootViewController else { return }
            var busy = top.isBeingPresented || top.isBeingDismissed
            while let next = top.presentedViewController {
                if next.isBeingDismissed || next.isBeingPresented { busy = true; break }
                top = next
            }
            if busy { try? await Task.sleep(for: .milliseconds(100)); continue }
            let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
            if let popover = sheet.popoverPresentationController {
                let source: UIView = anchor ?? top.view
                popover.sourceView = source
                popover.sourceRect = anchor == nil ? CGRect(x: source.bounds.midX, y: source.bounds.maxY - 80, width: 1, height: 1) : source.bounds
                if anchor == nil { popover.permittedArrowDirections = [] }
            }
            top.present(sheet, animated: true)
            return
        }
    }
}

// MARK: Pictures

/// The pictures made from recordings: the poster that stands for one in the list, and the tiles of the viewer's filmstrip.
/// Everything here is read and written off the main thread, and kept in `Caches/RecordingThumbs/<key>/` so a second opening
/// paints at once. The key holds the file's name, size and date: a replaced file never shows old pictures.
final class RecordingThumbs: @unchecked Sendable {
    static let shared = RecordingThumbs()

    struct Poster: @unchecked Sendable {
        let image: UIImage
        /// The moment the picture is from, and where the viewer opens.
        let time: Double
        /// How bright the recording's true first frame is (0...1).
        let firstLuma: Double
        let duration: Double
    }
    private final class Held { let poster: Poster; init(_ p: Poster) { poster = p } }
    private let memory = NSCache<NSString, Held>()
    @MainActor private var tail: Task<Void, Never>?

    static func folder(for file: URL) -> URL? {
        guard let stamp = RecordingLibrary.Stamp.of(file) else { return nil }
        return CaptureModel.thumbs.appendingPathComponent(RecordingViewer.cacheKey(fileName: file.lastPathComponent, size: stamp.size, modified: stamp.modified), isDirectory: true)
    }

    /// The poster for the list: one recording at a time, in the order asked (the list asks newest first), at low priority.
    @MainActor
    func queuedPoster(for file: URL) async -> Poster? {
        let previous = tail
        let mine = Task<Poster?, Never> { [self] in
            _ = await previous?.value
            return await poster(for: file, priority: .utility)
        }
        tail = Task { _ = await mine.value }
        return await mine.value
    }

    /// The poster now (the viewer asks this way: it does not wait behind the list).
    func poster(for file: URL, priority: TaskPriority) async -> Poster? {
        await Task.detached(priority: priority) { [self] () -> Poster? in
            guard let dir = Self.folder(for: file) else { return nil }
            let key = dir.lastPathComponent as NSString
            if let held = memory.object(forKey: key) { return held.poster }
            let picture = dir.appendingPathComponent("poster.jpg"), facts = dir.appendingPathComponent("poster.txt")
            if let text = try? String(contentsOf: facts, encoding: .utf8), let image = UIImage(contentsOfFile: picture.path) {
                let n = text.split(separator: " ").compactMap { Double($0) }
                if n.count == 3 {
                    let poster = Poster(image: image.preparingForDisplay() ?? image, time: n[0], firstLuma: n[1], duration: n[2])
                    memory.setObject(Held(poster), forKey: key)
                    return poster
                }
            }
            guard let made = await RecordingTools.poster(of: file) else { return nil }
            let image = UIImage(cgImage: made.image)
            let poster = Poster(image: image, time: made.time, firstLuma: made.firstLuma, duration: made.duration)
            memory.setObject(Held(poster), forKey: key)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try? image.jpegData(compressionQuality: 0.8)?.write(to: picture, options: .atomic)
            try? "\(made.time) \(made.firstLuma) \(made.duration)".write(to: facts, atomically: true, encoding: .utf8)
            return poster
        }.value
    }

    /// The filmstrip's tiles for `times`, handed over one by one from the left as they are ready. One image generator, small
    /// pictures, the nearest key frame, low priority; cancelled with the calling task (the viewer closing, or the recording
    /// being deleted).
    func strip(asset: AVAsset, file: URL, times: [Double], deliver: @escaping @MainActor @Sendable (Int, UIImage) -> Void) async {
        let work = Task.detached(priority: .utility) {
            let count = times.count
            let dir = Self.folder(for: file)
            if let dir { try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true) }
            let generator = AVAssetImageGenerator(asset: asset)
            generator.appliesPreferredTrackTransform = true
            generator.maximumSize = CGSize(width: 256, height: 256)
            // Any nearby frame will do (cheap), but never one from outside the tile's own slot: times are slot middles, so
            // the first one is half a slot.
            let slack = CMTime(seconds: times.first ?? 0, preferredTimescale: 600)
            generator.requestedTimeToleranceBefore = slack; generator.requestedTimeToleranceAfter = slack
            for (i, t) in times.enumerated() {
                if Task.isCancelled { generator.cancelAllCGImageGeneration(); return }
                let path = dir?.appendingPathComponent("strip-\(count)-\(i).jpg")
                var image = path.flatMap { UIImage(contentsOfFile: $0.path) }
                if image == nil, let made = try? await generator.image(at: CMTime(seconds: t, preferredTimescale: 600)).image {
                    let fresh = UIImage(cgImage: made)
                    image = fresh
                    if let path { try? fresh.jpegData(compressionQuality: 0.7)?.write(to: path, options: .atomic) }
                }
                if Task.isCancelled { generator.cancelAllCGImageGeneration(); return }
                if let image { let ready = image.preparingForDisplay() ?? image; await deliver(i, ready) }
            }
            if let dir { Self.prune(dir, keeping: count) }
        }
        await withTaskCancellationHandler { await work.value } onCancel: { work.cancel() }
    }

    /// Keeps the tiles of this count and of the one other count used most recently (a phone turned on its side and back, a
    /// window being resized): no pile of tile sets, one per width ever tried.
    private static func prune(_ dir: URL, keeping count: Int) {
        let fm = FileManager.default
        guard let files = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: [.contentModificationDateKey]) else { return }
        var newest: [Int: Date] = [:]
        var sets: [Int: [URL]] = [:]
        for f in files {
            let parts = f.deletingPathExtension().lastPathComponent.split(separator: "-")
            guard parts.count == 3, parts[0] == "strip", let n = Int(parts[1]) else { continue }
            sets[n, default: []].append(f)
            let d = (try? f.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            newest[n] = max(newest[n] ?? .distantPast, d)
        }
        let others = sets.keys.filter { $0 != count }.sorted { (newest[$0] ?? .distantPast) > (newest[$1] ?? .distantPast) }
        for n in others.dropFirst() { sets[n]?.forEach { try? fm.removeItem(at: $0) } }
    }
}

// MARK: The filmstrip

/// The recording as a row of small pictures: the playhead, a tick for each mark, and in Trim mode the two handles. One touch
/// surface: a drag scrubs (the picture follows the finger), a tap seeks, a tap on a tick lands exactly on that mark, and in
/// Trim mode a touch on a handle moves it. Time runs left to right in every language.
struct ViewerFilmstrip: View {
    @ObservedObject var model: RecordingViewerModel
    let width: CGFloat
    let height: CGFloat
    @State private var grab: RecordingViewer.Grab?
    @State private var handle: RecordingViewer.Handle?
    @State private var grabOffset: CGFloat = 0
    @State private var moved = false

    private var inset: CGFloat { CGFloat(RecordingViewer.timelineInset) }
    private func x(_ time: Double) -> CGFloat { CGFloat(RecordingViewer.x(for: time, duration: model.duration, width: Double(width))) }
    private func time(_ x: CGFloat) -> Double { RecordingViewer.time(forX: Double(x), duration: model.duration, width: Double(width)) }

    var body: some View {
        ZStack(alignment: .topLeading) {
            RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).fill(StudioTheme.surface2)
            tiles
            if let trim = model.trim { trimFrame(trim) }
            ticks
            if model.ready { playhead }
        }
        .frame(width: width, height: height)
        .contentShape(Rectangle())
        .gesture(drag)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(tr("Position"))
        .accessibilityValue(trf("%@ of %@", RecordingViewer.clock(model.position), RecordingViewer.clock(model.duration)))
        .accessibilityAdjustableAction { direction in model.adjustPosition(direction == .increment ? 1 : -1) }
        .accessibilityIdentifier("player-scrub")
        .overlay(alignment: .topLeading) { tickElements }
        .overlay(alignment: .topLeading) { handleElements }
        .environment(\.layoutDirection, .leftToRight)
        .opacity(model.ready ? 1 : StudioTheme.disabledOpacity)
        .allowsHitTesting(model.ready)
    }

    private var tiles: some View {
        HStack(spacing: 0) {
            ForEach(Array(model.tiles.enumerated()), id: \.offset) { _, image in
                StudioTheme.surface2
                    .overlay { if let image { Image(uiImage: image).resizable().aspectRatio(contentMode: .fill) } }
                    .clipped()
            }
        }
        .frame(width: max(width - 2 * inset, 0), height: height)
        .clipShape(RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous))
        // A hairline, so the strip's left end is seen even where the first pictures are as dark as the strip behind them.
        .overlay { RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1) }
        .offset(x: inset)
        .accessibilityHidden(true)
    }

    private func trimFrame(_ trim: RecordingViewer.Trim) -> some View {
        let a = x(trim.start), b = x(trim.end)
        return ZStack(alignment: .topLeading) {
            // What is cut away is dimmed.
            Rectangle().fill(Color.black.opacity(0.6)).frame(width: max(a - inset, 0), height: height).offset(x: inset)
            Rectangle().fill(Color.black.opacity(0.6)).frame(width: max(width - inset - b, 0), height: height).offset(x: b)
            // The kept part's frame: teal, never the yellow of the system's video viewer.
            Rectangle().fill(StudioTheme.accent).frame(width: max(b - a, 0), height: 3).offset(x: a)
            Rectangle().fill(StudioTheme.accent).frame(width: max(b - a, 0), height: 3).offset(x: a, y: height - 3)
            handleShape(leading: true, active: model.activeHandle == .start).offset(x: a - inset)
            handleShape(leading: false, active: model.activeHandle == .end).offset(x: b)
        }
        .frame(width: width, height: height, alignment: .topLeading)
    }

    private func handleShape(leading: Bool, active: Bool) -> some View {
        let r = StudioTheme.rXs
        return UnevenRoundedRectangle(topLeadingRadius: leading ? r : 0, bottomLeadingRadius: leading ? r : 0,
                                      bottomTrailingRadius: leading ? 0 : r, topTrailingRadius: leading ? 0 : r, style: .continuous)
            .fill(StudioTheme.accent)
            .overlay { UnevenRoundedRectangle(topLeadingRadius: leading ? r : 0, bottomLeadingRadius: leading ? r : 0,
                                              bottomTrailingRadius: leading ? 0 : r, topTrailingRadius: leading ? 0 : r, style: .continuous)
                .strokeBorder(Color.black.opacity(0.35), lineWidth: 1) }
            // The grip of the handle the frame-step buttons move is bright; the other is dark.
            .overlay { Capsule().fill(active ? Color.white : StudioTheme.onAccent.opacity(0.7)).frame(width: active ? 3 : 2, height: 14) }
            .frame(width: inset, height: height)
    }

    private var ticks: some View {
        ZStack(alignment: .topLeading) {
            ForEach(Array(model.marks.enumerated()), id: \.offset) { _, m in
                ZStack(alignment: .top) {
                    Rectangle().fill(StudioTheme.accent).frame(width: 3, height: height)
                        .overlay { Rectangle().strokeBorder(Color.black.opacity(0.45), lineWidth: 0.5) }
                    if model.trim == nil {
                        Circle().fill(StudioTheme.accent).overlay { Circle().strokeBorder(Color.black.opacity(0.45), lineWidth: 0.5) }
                            .frame(width: 8, height: 8).offset(y: -6)
                    }
                }
                .frame(width: 8, height: height, alignment: .top)
                .offset(x: x(m) - 4)
            }
        }
        .frame(width: width, height: height, alignment: .topLeading)
        .opacity(model.trim == nil ? 1 : 0.4)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var playhead: some View {
        RoundedRectangle(cornerRadius: 1.5).fill(Color.white)
            .overlay { RoundedRectangle(cornerRadius: 1.5).strokeBorder(Color.black.opacity(0.55), lineWidth: 0.5) }
            .frame(width: 3, height: height + 8)
            .offset(x: x(model.position) - 1.5, y: -4)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    /// The ticks for assistive tools and UI tests. They take no touch of their own (a touch near a tick is the strip's, which
    /// snaps to it), so two marks a few points apart never fight over a finger.
    @ViewBuilder private var tickElements: some View {
        if model.trim == nil {
            ZStack(alignment: .topLeading) {
                ForEach(Array(model.marks.enumerated()), id: \.offset) { i, m in
                    Color.clear.frame(width: 28, height: height)
                        .accessibilityElement()
                        .accessibilityAddTraits(.isButton)
                        .accessibilityLabel(trf("Mark %lld at %@", i + 1, RecordingViewer.clock(m)))
                        .accessibilityAction { model.jump(toMark: i) }
                        .accessibilityIdentifier("player-mark-\(i)")
                        .offset(x: x(m) - 14)
                }
            }
            .frame(width: width, height: height, alignment: .topLeading)
            .allowsHitTesting(false)
        }
    }

    @ViewBuilder private var handleElements: some View {
        if let trim = model.trim {
            ZStack(alignment: .topLeading) {
                handleElement(.start, at: trim.start, label: tr("Trim start"), id: "player-trim-start")
                handleElement(.end, at: trim.end, label: tr("Trim end"), id: "player-trim-end")
            }
            .frame(width: width, height: height, alignment: .topLeading)
            .allowsHitTesting(false)
        }
    }

    private func handleElement(_ which: RecordingViewer.Handle, at t: Double, label: String, id: String) -> some View {
        Color.clear.frame(width: 44, height: height)
            .accessibilityElement()
            .accessibilityLabel(label)
            .accessibilityValue(RecordingViewer.clock(t))
            .accessibilityAdjustableAction { direction in model.nudge(which, frames: direction == .increment ? 1 : -1) }
            .accessibilityIdentifier(id)
            .offset(x: x(t) - 22)
    }

    private var drag: some Gesture {
        DragGesture(minimumDistance: 0, coordinateSpace: .local)
            .onChanged { v in
                if grab == nil {
                    model.beginScrub()
                    if let trim = model.trim {
                        let g = RecordingViewer.grab(x: Double(v.startLocation.x), startX: Double(x(trim.start)), endX: Double(x(trim.end)))
                        grab = g
                        handle = RecordingViewer.resolve(g, dx: 0)
                        if let h = handle { grabOffset = v.startLocation.x - x(trim.time(of: h)) }
                    } else { grab = .scrub }
                }
                if abs(v.translation.width) > 4 || abs(v.translation.height) > 12 { moved = true }
                if let trim = model.trim {
                    if handle == nil, let g = grab, let h = RecordingViewer.resolve(g, dx: Double(v.translation.width)) { handle = h; grabOffset = 0 }
                    if let h = handle { model.moveHandle(h, to: time(v.location.x - grabOffset)) }
                    else if grab == .scrub { model.scrub(to: trim.clamp(time(v.location.x))) }
                } else {
                    model.scrub(to: time(v.location.x))
                }
            }
            .onEnded { v in
                if model.trim == nil, !moved,
                   let i = RecordingViewer.snap(x: Double(v.startLocation.x), marks: model.marks, duration: model.duration, width: Double(width)) {
                    model.jump(toMark: i)
                }
                grab = nil; handle = nil; grabOffset = 0; moved = false
            }
    }
}

// MARK: Toolbar buttons

/// What a toolbar button shows: its icon (a spinner while its work runs) and, where every button's word fits, its word.
struct ViewerToolLabel: View {
    let title: String
    let icon: String
    var showsTitle: Bool
    var sideBySide: Bool
    var busy = false
    var fontSize: CGFloat = 11

    var body: some View {
        Group {
            if sideBySide { HStack(spacing: 6) { mark; word } } else { VStack(spacing: 3) { mark; word } }
        }
    }
    private var mark: some View {
        ZStack {
            if busy { ProgressView().controlSize(.small).tint(StudioTheme.text) }
            else { Image(systemName: icon).font(.system(size: 18, weight: .medium)) }
        }
        .frame(width: 22, height: 22)
    }
    @ViewBuilder private var word: some View {
        if showsTitle { Text(title).font(.system(size: fontSize, weight: .medium)).lineLimit(1).fixedSize() }
    }
}

/// The toolbar's quiet tier: no fill until pressed. `selected` is the Mark button on a mark; `destructive` is Delete, the one
/// red thing on the screen.
struct ViewerToolStyle: ButtonStyle {
    var destructive = false
    var selected = false
    func makeBody(configuration: Configuration) -> some View { Drawn(style: self, configuration: configuration) }
    private struct Drawn: View {
        let style: ViewerToolStyle
        let configuration: ButtonStyleConfiguration
        @Environment(\.isEnabled) private var enabled
        var body: some View {
            let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
            configuration.label
                .foregroundStyle(style.selected ? StudioTheme.accent : style.destructive ? StudioTheme.liveText : StudioTheme.text)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(style.selected ? StudioTheme.accentSoft : configuration.isPressed ? StudioTheme.surface2 : .clear, in: shape)
                .overlay(shape.strokeBorder(style.selected ? StudioTheme.accent : .clear, lineWidth: 1))
                .contentShape(Rectangle())
                .opacity(enabled ? 1 : StudioTheme.disabledOpacity)
        }
    }
}

/// A quiet text button whose word grows with the person's text size, like the title beside it (Done, Cancel).
struct ViewerTextButtonStyle: ButtonStyle {
    var size: CGFloat
    func makeBody(configuration: Configuration) -> some View { Drawn(size: size, configuration: configuration) }
    private struct Drawn: View {
        let size: CGFloat
        let configuration: ButtonStyleConfiguration
        @Environment(\.isEnabled) private var enabled
        var body: some View {
            configuration.label
                .font(.system(size: size, weight: .medium)).foregroundStyle(StudioTheme.text).lineLimit(1)
                .padding(.horizontal, StudioTheme.s15)
                .frame(minWidth: 44, minHeight: 44)
                .background(configuration.isPressed ? StudioTheme.surface2 : .clear, in: Capsule())
                .contentShape(Capsule())
                .opacity(enabled ? 1 : StudioTheme.disabledOpacity)
        }
    }
}

// MARK: The list row

/// One recording in the Capture tab's list: its poster, what it is, when it was made and how long it is, and a quiet "…"
/// that holds Delete (which asks first).
struct RecordingRow: View {
    let recording: ScreenRecording
    let open: () -> Void
    let askDelete: (_ length: Double?) -> Void
    @State private var poster: RecordingThumbs.Poster?

    var body: some View {
        HStack(spacing: 4) {
            Button(action: open) {
                HStack(spacing: 12) {
                    thumbnail
                    VStack(alignment: .leading, spacing: 2) {
                        Text(recording.title).font(.subheadline.weight(.semibold)).lineLimit(1).truncationMode(.middle)
                        Text(recording.dateAndLength(poster?.duration)).font(.caption).monospacedDigit().foregroundStyle(SE.muted).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 56).contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityIdentifier("recording-" + recording.id)
            .contextMenu { Button(role: .destructive) { askDelete(poster?.duration) } label: { Label(tr("Delete recording"), systemImage: "trash") } }
            StudioMoreMenu(label: tr("More for this recording"), id: "recording-more-" + recording.id, items: [
                StudioMenuItem("Delete recording", systemImage: "trash", destructive: true) { askDelete(poster?.duration) },
            ])
        }
        .task(id: recording) { poster = await RecordingThumbs.shared.queuedPoster(for: recording.url) }
    }

    private var thumbnail: some View {
        RoundedRectangle(cornerRadius: 6, style: .continuous).fill(SE.surface2)
            .overlay {
                if let poster { Image(uiImage: poster.image).resizable().aspectRatio(contentMode: .fill).accessibilityIdentifier("recording-thumbnail") }
                else { Image(systemName: "film").foregroundStyle(SE.accent) }
            }
            .frame(width: 48, height: 48)
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            .accessibilityHidden(true)
    }
}
