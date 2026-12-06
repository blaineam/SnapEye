import AppKit
import SwiftUI
import AVKit
import SnapEyeKit
import SnapEyeMacCore
import UniformTypeIdentifiers

/// A finished recording: play, step one frame, mark as many moments as wanted and save every marked frame at full size, or save a
/// trimmed copy. The original is never changed. The file work is SnapEyeKit.RecordingTools (the same as on iPhone and iPad).
@MainActor
final class ReviewModel: ObservableObject {
    let url: URL
    @Published var duration = 0.0
    @Published var position = 0.0
    @Published private(set) var marks: [Double] = []
    @Published var trimStart = 0.0
    @Published var trimEnd = 0.0
    @Published var busy = false
    @Published var note: String?
    let frame = 1.0 / 30.0

    init(url: URL) { self.url = url }

    var name: String { url.deletingPathExtension().lastPathComponent }
    func load() async { duration = await RecordingTools.duration(of: url); trimEnd = duration }
    func seek(_ t: Double) { position = min(max(0, t), max(duration, 0)) }
    func step(_ n: Int) { seek(position + Double(n) * frame) }
    func mark() { if !marks.contains(where: { abs($0 - position) < 0.01 }) { marks.append(position); marks.sort() } }
    func unmark(_ i: Int) { if marks.indices.contains(i) { marks.remove(at: i) } }
    var canTrim: Bool { trimEnd - trimStart >= 0.25 && duration > 0 }

    /// Save the frames at `times` into `folder` as PNGs that never overwrite anything. Returns the files written.
    @discardableResult func saveStills(_ times: [Double], to folder: URL) async -> [URL] {
        busy = true; defer { busy = false }
        do {
            let images = try await RecordingTools.stills(from: url, at: times)
            let names = RecordingTools.stillNames(base: name, count: images.count)
            var files: [URL] = []
            for (i, img) in images.enumerated() {
                guard let png = RecordingTools.png(img) else { continue }
                let out = Naming.uniqueURL(dir: folder, name: names[i], exists: { FileManager.default.fileExists(atPath: $0.path) })
                try png.write(to: out); files.append(out)
            }
            note = files.count == 1 ? tr("Saved 1 frame.") : trf("Saved %lld frames.", files.count)
            return files
        } catch { note = tr("The frames could not be saved."); NSLog("SnapEye stills: %@", "\(error)"); return [] }
    }

    @discardableResult func saveTrimmedCopy() async -> URL? {
        busy = true; defer { busy = false }
        let out = Naming.uniqueURL(dir: url.deletingLastPathComponent(), name: name + " (trimmed).mp4", exists: { FileManager.default.fileExists(atPath: $0.path) })
        do {
            try await RecordingTools.trim(url, from: trimStart, to: trimEnd, output: out)
            note = tr("Saved a trimmed copy. The original is kept.")
            return out
        } catch { note = tr("The recording could not be trimmed."); NSLog("SnapEye trim: %@", "\(error)"); return nil }
    }

    static func time(_ s: Double) -> String { String(format: "%d:%02d.%d", Int(s) / 60, Int(s) % 60, Int((s * 10).truncatingRemainder(dividingBy: 10))) }
}

struct ReviewView: View {
    @StateObject var model: ReviewModel
    var stillsFolder: URL
    /// A picture in place of the player (store pictures: an offscreen player draws nothing).
    var poster: CGImage? = nil
    @State private var player = AVPlayer()

    var body: some View {
        VStack(spacing: 10) {
            Group {
                if let poster { Image(decorative: poster, scale: 1).resizable().scaledToFit() } else { VideoPlayer(player: player) }
            }.frame(minHeight: 280).accessibilityIdentifier("review-video")
            Slider(value: Binding(get: { model.position }, set: { move($0) }), in: 0...max(model.duration, 0.1)).accessibilityIdentifier("review-scrub").accessibilityLabel("Position")
            HStack {
                Text(ReviewModel.time(model.position)).monospacedDigit(); Spacer(); Text(ReviewModel.time(model.duration)).monospacedDigit()
            }.font(.caption).foregroundStyle(.secondary)
            HStack(spacing: 12) {
                Button { move(model.position - model.frame) } label: { Image(systemName: "backward.frame.fill") }.keyboardShortcut(.leftArrow, modifiers: []).accessibilityLabel("Back one frame").accessibilityIdentifier("review-frame-back")
                Button { player.rate == 0 ? player.play() : player.pause() } label: { Image(systemName: "playpause.fill") }.keyboardShortcut(.space, modifiers: []).accessibilityLabel("Play or pause").accessibilityIdentifier("review-play")
                Button { move(model.position + model.frame) } label: { Image(systemName: "forward.frame.fill") }.keyboardShortcut(.rightArrow, modifiers: []).accessibilityLabel("Forward one frame").accessibilityIdentifier("review-frame-forward")
                Button { model.mark() } label: { Label("Mark this moment", systemImage: "mappin.and.ellipse") }.keyboardShortcut("m", modifiers: []).accessibilityIdentifier("review-mark")
                Button("Save this frame") { Task { await model.saveStills([model.position], to: stillsFolder) } }.disabled(model.busy).accessibilityIdentifier("review-save-frame")
                Spacer()
            }
            if !model.marks.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(Array(model.marks.enumerated()), id: \.offset) { i, m in
                            HStack(spacing: 4) {
                                Button(ReviewModel.time(m)) { move(m) }.monospacedDigit().accessibilityIdentifier("review-mark-\(i)")
                                Button { model.unmark(i) } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.borderless).accessibilityLabel("Remove mark").accessibilityIdentifier("review-mark-remove-\(i)")
                            }
                        }
                    }
                }
                Button("Save all marked frames") { Task { await model.saveStills(model.marks, to: stillsFolder) } }.buttonStyle(.borderedProminent).disabled(model.busy).accessibilityIdentifier("review-save-marked")
            }
            GroupBox("Trim") {
                VStack(alignment: .leading) {
                    HStack { Text("From"); Slider(value: $model.trimStart, in: 0...max(model.duration, 0.1)).accessibilityIdentifier("review-trim-start"); Text(ReviewModel.time(model.trimStart)).monospacedDigit() }
                    HStack { Text("To"); Slider(value: $model.trimEnd, in: 0...max(model.duration, 0.1)).accessibilityIdentifier("review-trim-end"); Text(ReviewModel.time(model.trimEnd)).monospacedDigit() }
                    HStack {
                        Button("Start here") { model.trimStart = model.position }.accessibilityIdentifier("review-trim-set-start")
                        Button("End here") { model.trimEnd = model.position }.accessibilityIdentifier("review-trim-set-end")
                        Spacer()
                        Button("Save trimmed copy") { Task { await model.saveTrimmedCopy() } }.disabled(!model.canTrim || model.busy).accessibilityIdentifier("review-trim-save")
                    }
                }
            }
            if let n = model.note { Text(n).font(.footnote).foregroundStyle(.secondary).accessibilityIdentifier("review-note") }
        }
        .padding(14).frame(minWidth: 640, minHeight: 560)
        .task {
            player.replaceCurrentItem(with: AVPlayerItem(url: model.url))
            await model.load()
        }
        .onDisappear { player.pause() }
    }

    private func move(_ t: Double) {
        player.pause(); model.seek(t)
        player.seek(to: CMTime(seconds: model.position, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
    }
}

@MainActor
final class ReviewWindowController: NSObject, NSWindowDelegate {
    static let shared = ReviewWindowController()
    private var windows: [NSWindow] = []

    /// Open a recording (stills go to `stillsFolder`).
    func open(_ url: URL, stillsFolder: URL) {
        let w = NSWindow(contentRect: NSRect(x: 220, y: 160, width: 760, height: 640), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        w.title = url.lastPathComponent; w.isReleasedWhenClosed = false; w.delegate = self
        w.contentView = NSHostingView(rootView: ReviewView(model: ReviewModel(url: url), stillsFolder: stillsFolder))
        windows.append(w)
        NSApp.setActivationPolicy(.regular); w.makeKeyAndOrderFront(nil); NSApp.activate(ignoringOtherApps: true)
    }

    /// Pick any recording (a screen recording or a Studio recording) and review it.
    func chooseAndOpen(start folder: URL?, stillsFolder: URL) {
        let panel = NSOpenPanel(); panel.allowedContentTypes = [.movie, .mpeg4Movie, .quickTimeMovie]; panel.directoryURL = folder
        guard panel.runModal() == .OK, let url = panel.url else { return }
        open(url, stillsFolder: stillsFolder)
    }

    func windowWillClose(_ notification: Notification) { windows.removeAll { $0 === (notification.object as? NSWindow) } }
}
