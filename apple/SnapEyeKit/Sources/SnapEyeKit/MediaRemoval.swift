import Foundation

/// Why a video cannot be taken out of the project at this moment. The engine decides (it knows what is on air, in Preview,
/// playing or being recorded) and says a code on the clip; the words are the app's, in the person's language.
public enum MediaRemovalBlock: String, Sendable, Equatable, CaseIterable {
    case onAir = "media_on_air"
    case inPreview = "media_in_preview"
    case playing = "media_playing"
    case recording = "media_recorded"

    public init?(code: String?) { guard let code, let b = MediaRemovalBlock(rawValue: code) else { return nil }; self = b }

    /// A plain sentence that says what is in the way and what to do. A video on air is never removed under the picture:
    /// the person takes another scene first (removing "after it goes off air" would be a removal nobody sees happen).
    public func message(name: String) -> String {
        switch self {
        case .onAir: return trf("%@ is on air. Take another scene first, then remove it.", name)
        case .inPreview: return trf("%@ is picked as the next scene. Pick another scene first, then remove it.", name)
        case .playing: return trf("%@ is playing. Stop it first, then remove it.", name)
        case .recording: return trf("%@ is in the show that is being recorded. Stop the recording first, then remove it.", name)
        }
    }
}

/// A video the person asked to remove: a clip in the show (which says if the engine would refuse), or a file in the pool.
public struct MediaRemoveRequest: Equatable, Identifiable {
    public var clip: MediaClip?
    public var item: MediaItem?
    public var id: String { clip.map { "clip:" + $0.id } ?? "item:" + (item?.id ?? "") }
    public var name: String { clip?.name ?? item?.name ?? "" }
    public var blocked: MediaRemovalBlock? { MediaRemovalBlock(code: clip?.removeBlocked) }
    public init(clip: MediaClip) { self.clip = clip }
    public init(item: MediaItem) { self.item = item }
}

/// What the person is asked to confirm, and what is left alone.
public enum MediaRemovalWords {
    public static func title(name: String) -> String { trf("Remove \"%@\"?", name) }
    public static let note = tr("It is taken out of this project, with its scenes and steps. Your original video is not touched.")
}

/// The app's own copies of the videos people bring in. A video added from Photos or Files is copied into the app's folder
/// (the engine opens files by path); removing it from the project frees that copy. The original is never touched: only a
/// path inside the app's own media folder is ever deleted, whatever the engine or a saved project says.
public enum MediaStorage {
    /// Whether `path` lies inside `folder` (links and `..` resolved, so a path cannot step out of it).
    public static func isInside(_ path: String, folder: URL) -> Bool {
        guard !path.isEmpty else { return false }
        let f = folder.resolvingSymlinksInPath().standardizedFileURL.path
        let p = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL.path
        return p.hasPrefix(f.hasSuffix("/") ? f : f + "/")
    }

    /// Deletes the copy at `path` (and the thumbnail made beside it) when it is in `folder`. An import is a folder of its own
    /// directly inside `folder` (`<folder>/<id>/<name>.mp4`): that folder goes with it. Returns whether anything was deleted;
    /// a file that is already gone, or one outside `folder`, deletes nothing and is no error.
    @discardableResult
    public static func deleteImportedCopy(path: String, folder: URL, fileManager fm: FileManager = .default) -> Bool {
        guard isInside(path, folder: folder) else { return false }
        let file = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL
        let root = folder.resolvingSymlinksInPath().standardizedFileURL
        let thumb = file.deletingPathExtension().appendingPathExtension("thumb.png")
        var gone = false
        for u in [file, thumb] where fm.fileExists(atPath: u.path) { if (try? fm.removeItem(at: u)) != nil { gone = true } }
        // the import's own folder, once it holds nothing else
        let dir = file.deletingLastPathComponent()
        if dir.deletingLastPathComponent().standardizedFileURL.path == root.path,
           (try? fm.contentsOfDirectory(atPath: dir.path))?.isEmpty ?? false {
            if (try? fm.removeItem(at: dir)) != nil { gone = true }
        }
        return gone
    }
}

extension StudioModel {
    /// Take a video out of the project: its clips, their scenes and steps go (the engine does that and lets go of the file), and
    /// then the app's own copy is deleted so the storage is freed. Returns whether it was removed.
    ///
    /// Nothing is removed while the engine says no (on air, in Preview, playing, being recorded): the reason is shown in plain
    /// words and nothing changes. The person's original in Photos or Files is never touched (`folder` is only the app's own
    /// media folder; nil where the app does not copy imports, which is the Mac).
    @discardableResult
    public func removeMedia(_ clip: MediaClip, ownedFolder folder: URL?) async -> Bool {
        if let b = MediaRemovalBlock(code: clip.removeBlocked) { await showMessage(b.message(name: clip.name), kind: .hint); return false }
        return await removeMedia(id: clip.mediaID ?? clip.id, path: clip.path, ownedFolder: folder)
    }

    /// The same for a file in the pool that no clip plays.
    @discardableResult
    public func removeMedia(_ item: MediaItem, ownedFolder folder: URL?) async -> Bool {
        await removeMedia(id: item.id, path: item.path, ownedFolder: folder)
    }

    private func removeMedia(id: String, path: String, ownedFolder folder: URL?) async -> Bool {
        await press("media_remove", arg: ["id": id])
        guard message == nil else { return false }
        // The engine's reply no longer has the file or any clip on it, and its decoders have let go: only now is the copy deleted.
        guard !state.mediaPool.contains(where: { $0.id == id }), !state.clips.contains(where: { $0.mediaID == id || $0.id == id }) else { return false }
        if let folder { MediaStorage.deleteImportedCopy(path: path, folder: folder) }
        return true
    }
}
