import Foundation
import AVFoundation
import SwiftUI
#if canImport(ImageIO)
import ImageIO
import UniformTypeIdentifiers
#endif

/// What the engine needs to know about a video file before it can put it in the media pool: the engine cannot decode,
/// so the app probes the file (AVFoundation) and passes the facts with `media_import`.
public struct MediaInfo: Equatable, Sendable {
    public var durationUs: Int64
    public var sizeBytes: Int64
    public var hasAudio: Bool
    public var hasVideo: Bool
    public var width: Int
    public var height: Int
    /// A small JPEG as a data URL (what the page and the views show), nil when no picture could be made.
    public var thumbnail: String?
}

public enum MediaProbe {
    public struct Failure: Error, LocalizedError { public var errorDescription: String? }

    /// Read a video file's length, size, tracks and a thumbnail from near the start.
    public static func probe(_ url: URL, thumbnailWidth: Int = 160) async throws -> MediaInfo {
        let asset = AVURLAsset(url: url)
        let duration = try await asset.load(.duration)
        guard duration.isNumeric, duration.seconds > 0 else { throw Failure(errorDescription: "That file has no length I can read.") }
        let video = try await asset.loadTracks(withMediaType: .video)
        let audio = try await asset.loadTracks(withMediaType: .audio)
        guard let v = video.first else { throw Failure(errorDescription: "There is no video in that file.") }
        let size = try await v.load(.naturalSize).applying(try await v.load(.preferredTransform))
        let bytes = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize).map(Int64.init) ?? 0
        return MediaInfo(durationUs: Int64((duration.seconds * 1_000_000).rounded()), sizeBytes: bytes,
                         hasAudio: !audio.isEmpty, hasVideo: true,
                         width: Int(abs(size.width)), height: Int(abs(size.height)),
                         thumbnail: await thumbnail(asset, at: min(1.0, duration.seconds / 2), width: thumbnailWidth))
    }

    static func thumbnail(_ asset: AVURLAsset, at seconds: Double, width: Int) async -> String? {
        let gen = AVAssetImageGenerator(asset: asset)
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: width, height: width)
        guard let (image, _) = try? await gen.image(at: CMTime(seconds: seconds, preferredTimescale: 600)) else { return nil }
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.7] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { return nil }
        return "data:image/jpeg;base64," + (data as Data).base64EncodedString()
    }
}

extension StudioModel {
    /// Put a video file in the media pool (and make a clip of it). The file path is what the engine's decoder opens,
    /// so the file must stay where it is (the app copies security-scoped files into its own folder first).
    @discardableResult
    public func importMedia(_ url: URL, name: String? = nil, asClip: Bool = true) async -> Bool {
        do {
            let info = try await MediaProbe.probe(url)
            var arg: [String: Any] = [
                "path": url.path, "name": name ?? url.deletingPathExtension().lastPathComponent,
                "duration_us": info.durationUs, "size_bytes": info.sizeBytes, "has_audio": info.hasAudio,
                "width": info.width, "height": info.height, "clip": asClip,
            ]
            if let t = info.thumbnail { arg["thumbnail"] = t }
            await press("media_import", arg: arg)
            return message == nil
        } catch {
            await showMessage(error.localizedDescription)
            return false
        }
    }
}

/// One clip as the views show it.
public struct StudioClipItem: Identifiable, Equatable {
    public var id: String
    public var name: String
    public var state: String            // idle, playing, paused, ended
    public var positionMs: Double
    public var durationMs: Double
    public var hasAudio: Bool
    public var loop: Bool
    public var volume: Double
    public var playOnTake: Bool
    public var onEnd: String
    public var thumb: String?
    public var sceneId: String?
    public var error: String?

    public init?(_ item: StudioItem) {
        guard item.kind == "clip" else { return nil }
        let r = item.raw
        id = item.itemID; name = item.name
        state = r["state"]?.string ?? "idle"
        positionMs = r["positionMs"]?.double ?? 0
        durationMs = max(1, r["durationMs"]?.double ?? 1)
        hasAudio = r["hasAudio"]?.bool ?? false
        loop = r["loop"]?.bool ?? false
        volume = r["volume"]?.double ?? 1
        playOnTake = r["playOnTake"]?.bool ?? true
        onEnd = r["onEnd"]?.string ?? "hold"
        thumb = r["thumb"]?.string.flatMap { $0.isEmpty ? nil : $0 }
        sceneId = r["sceneId"]?.string
        error = r["error"]?.string
    }

    public var playing: Bool { state == "playing" }
    public var progress: Double { min(1, max(0, positionMs / durationMs)) }
    /// "0:12 / 1:30"
    public var timeText: String { Self.clock(positionMs) + " / " + Self.clock(durationMs) }
    static func clock(_ ms: Double) -> String { let s = Int(ms / 1000); return "\(s / 60):" + String(format: "%02d", s % 60) }
    /// The thumbnail as an image, decoded from its data URL.
    public var thumbImage: CGImage? {
        guard let t = thumb, let comma = t.firstIndex(of: ","), let data = Data(base64Encoded: String(t[t.index(after: comma)...])),
              let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(src, 0, nil)
    }
}

extension StudioState {
    public var clips: [StudioClipItem] { items.compactMap(StudioClipItem.init) }
    /// Files in the pool that no clip was made from.
    public var looseMedia: [StudioItem] { items("media_item") }
}

/// The media pool and clip transport: thumbnails, length, audio badge, play/pause/stop/restart, a seek bar, loop,
/// volume, play-on-take and a button that makes the clip's scene. Shared by the iPad/iPhone app and the Mac app.
public struct MediaPoolView: View {
    @ObservedObject var model: StudioModel
    var onImport: (() -> Void)?
    public init(model: StudioModel, onImport: (() -> Void)? = nil) { self.model = model; self.onImport = onImport }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Video clips").font(.headline)
                Spacer()
                if let onImport { Button { onImport() } label: { Label("Add video", systemImage: "plus") }.accessibilityIdentifier("studio-media-add") }
            }
            if model.state.clips.isEmpty {
                Text("Add a video file to play it with its sound on a cue.").font(.footnote).foregroundStyle(.secondary)
                    .accessibilityIdentifier("studio-media-empty")
            }
            ForEach(model.state.clips) { clip in ClipRow(clip: clip, model: model) }
        }
        .accessibilityIdentifier("studio-media")
    }
}

struct ClipRow: View {
    let clip: StudioClipItem
    @ObservedObject var model: StudioModel
    @State private var scrub: Double?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                thumb
                VStack(alignment: .leading, spacing: 2) {
                    Text(clip.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                    HStack(spacing: 6) {
                        Text(clip.timeText).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        if clip.hasAudio { Image(systemName: "speaker.wave.2.fill").font(.caption).accessibilityLabel("Has sound") }
                        else { Image(systemName: "speaker.slash").font(.caption).foregroundStyle(.secondary).accessibilityLabel("No sound") }
                        if clip.loop { Image(systemName: "repeat").font(.caption).accessibilityLabel("Loops") }
                    }
                    if let e = clip.error { Text(e).font(.caption).foregroundStyle(SE.rec) }
                }
                Spacer()
                transport
            }
            ProgressView(value: scrub ?? clip.progress).accessibilityIdentifier("studio-clip-progress-\\(clip.id)")
            Slider(value: Binding(get: { scrub ?? clip.progress }, set: { scrub = $0 }), in: 0...1) { editing in
                if !editing, let v = scrub { Task { await model.press("media_seek", arg: ["clip": clip.id, "ms": Int(v * clip.durationMs)]); scrub = nil } }
            }
            .accessibilityIdentifier("studio-clip-seek-\\(clip.id)").accessibilityLabel("Position")
            HStack {
                Toggle("Loop", isOn: Binding(get: { clip.loop }, set: { v in Task { await model.press("media_set", arg: ["id": clip.id, "loop": v]) } }))
                    .accessibilityIdentifier("studio-clip-loop-\\(clip.id)")
                Toggle("Play on take", isOn: Binding(get: { clip.playOnTake }, set: { v in Task { await model.press("media_set", arg: ["id": clip.id, "playOnTake": v]) } }))
                    .accessibilityIdentifier("studio-clip-playontake-\\(clip.id)")
                if clip.sceneId == nil { Button("Make scene") { Task { await model.press("media_scene", arg: ["id": clip.id]) } }.accessibilityIdentifier("studio-clip-scene-\\(clip.id)") }
            }.font(.caption)
            if clip.hasAudio {
                HStack {
                    Image(systemName: "speaker.fill").font(.caption)
                    Slider(value: Binding(get: { clip.volume }, set: { v in Task { await model.press("media_set_volume", arg: ["clip": clip.id, "volume": v]) } }), in: 0...1.5)
                        .accessibilityIdentifier("studio-clip-volume-\\(clip.id)").accessibilityLabel("Volume")
                }
            }
        }
        .padding(10).background(SE.surface2).clipShape(RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-clip-\\(clip.id)")
    }

    private var thumb: some View {
        Group {
            if let img = clip.thumbImage { Image(decorative: img, scale: 1).resizable().scaledToFill() }
            else { Rectangle().fill(.gray.opacity(0.3)).overlay(Image(systemName: "film")) }
        }
        .frame(width: 80, height: 45).clipShape(RoundedRectangle(cornerRadius: 6))
    }

    private var transport: some View {
        HStack(spacing: 6) {
            Button { Task { await model.press(clip.playing ? "media_pause" : "media_play", arg: ["clip": clip.id]) } } label: {
                Image(systemName: clip.playing ? "pause.fill" : "play.fill") }
                .accessibilityIdentifier("studio-clip-playpause-\\(clip.id)").accessibilityLabel(clip.playing ? "Pause" : "Play")
            Button { Task { await model.press("media_stop", arg: ["clip": clip.id]) } } label: { Image(systemName: "stop.fill") }
                .accessibilityIdentifier("studio-clip-stop-\\(clip.id)").accessibilityLabel("Stop")
            Button { Task { await model.press("media_restart", arg: ["clip": clip.id]) } } label: { Image(systemName: "backward.end.fill") }
                .accessibilityIdentifier("studio-clip-restart-\\(clip.id)").accessibilityLabel("Restart")
        }.buttonStyle(.bordered)
    }
}
