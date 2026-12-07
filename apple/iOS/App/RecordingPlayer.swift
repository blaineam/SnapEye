import SwiftUI
import AVKit
import SnapEyeKit

/// A finished screen recording: play, scrub (one frame at a time for precision), mark as many moments as wanted and save or share
/// every marked frame at full resolution in one action, trim to a copy (the original is kept), save the recording to Photos.
struct RecordingPlayer: View {
    let recording: ScreenRecording
    @ObservedObject var model: CaptureModel
    let close: () -> Void

    @State private var player = AVPlayer()
    @State private var duration = 0.0
    @State private var position = 0.0
    @State private var marks: [Double] = []
    @State private var trimStart = 0.0
    @State private var trimEnd = 0.0
    @State private var busy = false
    @State private var note: String?
    @State private var shareItems: [URL] = []
    @State private var observer: Any?
    /// Width over height of the recording itself (a phone screen is tall, a landscape app or a clip is wide).
    @State private var shape: CGFloat = 9.0 / 16.0
    private let frame = 1.0 / 30.0

    var body: some View {
        NavigationStack {
            GeometryReader { geo in
                if geo.size.width > geo.size.height && geo.size.width >= 800 {
                    // A wide screen: the recording large on the left, what to do with it in a column on the right.
                    HStack(alignment: .top, spacing: 16) {
                        VStack(spacing: 14) { video(maxHeight: .infinity); timeline }
                        ScrollView { VStack(spacing: 14) { tools } }.frame(width: 380)
                    }.padding(16)
                } else {
                    ScrollView {
                        VStack(spacing: 14) { video(maxHeight: 420); timeline; tools }
                            .padding(16).frame(maxWidth: 640).frame(maxWidth: .infinity)
                    }
                }
            }
            .background(SE.bg)
            .navigationTitle(recording.name).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done", action: close).accessibilityIdentifier("player-done") }
                ToolbarItem(placement: .topBarLeading) {
                    ShareLink(item: recording.url) { Image(systemName: "square.and.arrow.up") }.accessibilityLabel("Share recording")
                }
            }
        }
        .preferredColorScheme(.dark)
        .task {
            player.replaceCurrentItem(with: AVPlayerItem(url: recording.url))
            duration = await RecordingTools.duration(of: recording.url); trimEnd = duration
            if let track = try? await AVURLAsset(url: recording.url).loadTracks(withMediaType: .video).first,
               let (size, turn) = try? await track.load(.naturalSize, .preferredTransform) {
                let r = size.applying(turn)
                if abs(r.height) > 0 { shape = abs(r.width) / abs(r.height) }
            }
            observer = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.1, preferredTimescale: 600), queue: .main) { t in
                if t.seconds.isFinite, player.rate != 0 { position = t.seconds }
            }
        }
        .onDisappear { player.pause(); if let observer { player.removeTimeObserver(observer) }; observer = nil }
    }

    func video(maxHeight: CGFloat) -> some View {
        VideoPlayer(player: player).aspectRatio(shape, contentMode: .fit).frame(maxHeight: maxHeight)
            .clipShape(RoundedRectangle(cornerRadius: SE.rMd, style: .continuous)).accessibilityIdentifier("player-video")
    }

    @ViewBuilder var tools: some View {
        SECard {
            HStack {
                Button { step(-1) } label: { Image(systemName: "backward.frame.fill") }.accessibilityLabel("Back one frame").accessibilityIdentifier("player-frame-back")
                Spacer()
                Button { toggle() } label: { Image(systemName: player.rate == 0 ? "play.fill" : "pause.fill") }.accessibilityLabel("Play or pause").accessibilityIdentifier("player-play")
                Spacer()
                Button { step(1) } label: { Image(systemName: "forward.frame.fill") }.accessibilityLabel("Forward one frame").accessibilityIdentifier("player-frame-forward")
            }.font(.title2).frame(minHeight: 44)
            Button { mark() } label: { Label("Mark this moment", systemImage: "mappin.and.ellipse") }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("player-mark")
            Button { Task { await saveStills([position]) } } label: { Label("Save this frame", systemImage: "photo") }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("player-save-frame").disabled(busy)
        }
        if !marks.isEmpty { marksCard }
        trimCard
        if let note { Text(note).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("player-note") }
    }

    var timeline: some View {
        VStack(spacing: 4) {
            ZStack(alignment: .topLeading) {
                Slider(value: Binding(get: { position }, set: { seek($0) }), in: 0...max(duration, 0.1)).accessibilityIdentifier("player-scrub").accessibilityLabel("Position")
                GeometryReader { geo in
                    ForEach(marks, id: \.self) { m in
                        Rectangle().fill(SE.accent).frame(width: 3, height: 14).offset(x: 14 + (geo.size.width - 28) * (m / max(duration, 0.1)), y: -10)
                    }
                }.allowsHitTesting(false).frame(height: 0)
            }
            HStack { Text(Self.time(position)); Spacer(); Text(Self.time(duration)) }.font(.caption.monospacedDigit()).foregroundStyle(SE.muted)
        }
    }

    var marksCard: some View {
        SECard {
            Text("Marked moments").font(.headline)
            ForEach(Array(marks.enumerated()), id: \.offset) { i, m in
                HStack {
                    Button { seek(m) } label: { Text(verbatim: "\(i + 1).  \(Self.time(m))").monospacedDigit() }.accessibilityIdentifier("player-mark-\(i)")
                    Spacer()
                    Button { marks.remove(at: i) } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(SE.muted) }
                        .accessibilityLabel("Remove mark").accessibilityIdentifier("player-mark-remove-\(i)")
                }.frame(minHeight: 36)
            }
            Button { Task { await saveStills(marks) } } label: { Label("Save all marked frames", systemImage: "photo.on.rectangle") }
                .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("player-save-marked").disabled(busy)
            if !shareItems.isEmpty {
                ShareLink(items: shareItems) { Label("Share the stills", systemImage: "square.and.arrow.up") }.accessibilityIdentifier("player-share-stills")
            }
        }
    }

    var trimCard: some View {
        SECard {
            Text("Trim").font(.headline)
            HStack { Text("From"); Spacer(); Text(Self.time(trimStart)).monospacedDigit() }
            Slider(value: $trimStart, in: 0...max(duration, 0.1)).accessibilityIdentifier("player-trim-start").accessibilityLabel("Trim start")
            HStack { Text("To"); Spacer(); Text(Self.time(trimEnd)).monospacedDigit() }
            Slider(value: $trimEnd, in: 0...max(duration, 0.1)).accessibilityIdentifier("player-trim-end").accessibilityLabel("Trim end")
            Button { Task { await trim() } } label: { Label("Save trimmed copy", systemImage: "scissors") }
                .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("player-trim-save").disabled(busy || trimEnd - trimStart < 0.2)
            Button { Task { await saveToPhotos() } } label: { Label("Save recording to Photos", systemImage: "square.and.arrow.down") }
                .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("player-save-photos").disabled(busy)
        }
    }

    static func time(_ s: Double) -> String { String(format: "%d:%02d.%d", Int(s) / 60, Int(s) % 60, Int((s * 10).truncatingRemainder(dividingBy: 10))) }
    func seek(_ t: Double) {
        position = min(max(0, t), duration)
        player.seek(to: CMTime(seconds: position, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
    }
    func step(_ n: Int) { player.pause(); seek(position + Double(n) * frame) }
    func toggle() { if player.rate == 0 { player.play() } else { player.pause() } }
    func mark() { if !marks.contains(where: { abs($0 - position) < 0.01 }) { marks.append(position); marks.sort() } }

    func saveStills(_ times: [Double]) async {
        busy = true; defer { busy = false }
        do {
            let images = try await RecordingTools.stills(from: recording.url, at: times)
            let names = RecordingTools.stillNames(base: recording.name, count: images.count)
            var saved = 0, files: [URL] = []
            for (i, img) in images.enumerated() {
                if let png = RecordingTools.png(img) {
                    let f = FileManager.default.temporaryDirectory.appendingPathComponent(names[i]); try? png.write(to: f); files.append(f)
                }
                if await Photos.savePhoto(UIImage(cgImage: img)) { saved += 1 }
            }
            shareItems = files
            note = saved == images.count ? (saved == 1 ? tr("Saved 1 frame to Photos.") : trf("Saved %lld frames to Photos.", saved)) : tr("Photos access is off, so the frames couldn't be saved.")
        } catch { note = error.localizedDescription }
    }

    func trim() async {
        busy = true; defer { busy = false }
        let out = recording.url.deletingLastPathComponent().appendingPathComponent(recording.name + " (trimmed).mp4")
        do {
            try await RecordingTools.trim(recording.url, from: trimStart, to: trimEnd, output: out)
            model.refresh(); note = tr("Saved a trimmed copy. The original is kept.")
        } catch { note = error.localizedDescription }
    }

    func saveToPhotos() async {
        busy = true; defer { busy = false }
        note = await Photos.saveVideo(recording.url) ? tr("Saved the recording to Photos.") : tr("Photos access is off, so the recording couldn't be saved.")
    }
}
