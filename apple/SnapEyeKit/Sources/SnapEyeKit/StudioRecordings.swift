import SwiftUI
import AVKit

// Where Studio recordings are, and what became of them. A Studio recording is a folder, "SnapEye Studio <unix time>", holding
// program.mp4 (what went out), one iso-<source>.mp4 per source, edit-list.json and iso.json (the manifest: length, problems).
// On the phone the folder lives in Documents/SnapEye Studio, which the Files app shows under On My iPhone > SnapEye.

/// One recording folder as the person sees it.
public struct StudioRecordingEntry: Identifiable, Equatable, Sendable {
    public var folder: URL
    public var date: Date
    public var lengthSeconds: Double?
    public var programURL: URL?
    public var sizeBytes: Int64
    public var sourceFiles: Int
    /// What the engine said went wrong, in its words, with the folder's paths taken out.
    public var problems: [String]
    /// Why the recording ended early, when it did ("recording stopped: …").
    public var stoppedReason: String?
    public var finished: Bool
    /// What the program drew, and what its rate allowed for the recording's length (from the manifest; older recordings: from the
    /// engine's own "drew N of M" sentence). Nil when the recording does not say.
    public var programPictures: Int?
    public var programExpected: Int?

    public var id: String { folder.lastPathComponent }

    public enum Status: Equatable, Sendable { case complete, withProblems, stoppedEarly, notFinished, noVideo }
    public var status: Status {
        if programURL == nil { return finished ? .noVideo : .notFinished }
        if !finished { return .notFinished }
        if stoppedReason != nil { return .stoppedEarly }
        return problems.isEmpty ? .complete : .withProblems
    }
    /// A short title: the date and time it was made.
    public var title: String { date.formatted(date: .abbreviated, time: .shortened) }
    public var statusText: String {
        switch status {
        case .complete: return tr("Saved")
        case .withProblems: return tr("Saved, with problems")
        case .stoppedEarly: return tr("Stopped early")
        case .notFinished: return tr("Not finished")
        case .noVideo: return tr("No video was saved")
        }
    }
    /// The reason in a sentence, or nil for a clean recording.
    public var reason: String? {
        switch status {
        case .complete: return nil
        case .stoppedEarly: return trf("The recording stopped on its own after %@. %@", Self.clock(lengthSeconds), stoppedReason.map { StudioRecordingWords.plain($0).sentence } ?? "")
        case .withProblems: return StudioRecordingWords.sentences(problems).joined(separator: "\n")
        case .notFinished: return tr("The app closed or was stopped while this was recording, so it was never finished. The pictures that reached the file may still play.")
        case .noVideo: return problems.isEmpty ? tr("The recording has no program video.") : StudioRecordingWords.sentences(problems).joined(separator: "\n")
        }
    }
    /// The engine's own text for what went wrong (paths cut to file names), behind the "Details" tap. Nil when there is none.
    public var technicalDetails: String? {
        let lines = (stoppedReason.map { ["recording stopped: " + $0] } ?? []) + problems
        return lines.isEmpty ? nil : lines.joined(separator: "\n\n")
    }
    /// The rate the program really kept, in plain words: "29.8 pictures a second", and ", 2733 skipped" when the phone left some out
    /// to keep up. Nil when the recording does not say (a recording from before the engine counted them, with nothing skipped).
    public var rateText: String? {
        guard let drawn = programPictures, let expected = programExpected, let seconds = lengthSeconds, seconds > 1 else { return nil }
        let rate = Self.rateWords(Double(drawn) / seconds)
        let skipped = max(0, expected - drawn)
        // A handful of pictures lost at the start or end is not "skipped to keep up".
        return skipped * 100 > expected * 2 ? trf("%@ pictures a second, %@ skipped", rate, String(skipped)) : trf("%@ pictures a second", rate)
    }
    static func rateWords(_ perSecond: Double) -> String { perSecond.formatted(.number.precision(.fractionLength(1))) }
    /// The numbers the engine's own sentence holds ("program: 2397 pictures were skipped to keep up (the program drew 941 of the 3338 its rate allows)").
    static func counts(in problems: [String]) -> (drawn: Int, expected: Int)? {
        for p in problems {
            if let m = p.range(of: #"the program drew ([0-9]+) of the ([0-9]+)"#, options: .regularExpression) {
                let n = p[m].split(whereSeparator: { !$0.isNumber }).compactMap { Int($0) }
                if n.count == 2 { return (n[0], n[1]) }
            }
        }
        return nil
    }
    public static func clock(_ seconds: Double?) -> String {
        guard let seconds else { return "0:00" }
        let s = Int(seconds.rounded())
        return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }
    public var sizeText: String { ByteCountFormatter.string(fromByteCount: sizeBytes, countStyle: .file) }
    /// "1:14 · 41 MB"
    public var detail: String { Self.clock(lengthSeconds) + " · " + sizeText }
}

public enum StudioRecordings {
    /// Documents/SnapEye Studio on iOS (where the app records), nil where a host records elsewhere.
    public static func defaultRoot() -> URL? {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first?.appendingPathComponent("SnapEye Studio", isDirectory: true)
    }

    /// Every recording folder under `root`, newest first. A folder with no manifest is listed too (a recording that never finished).
    public static func scan(root: URL) -> [StudioRecordingEntry] {
        let fm = FileManager.default
        let names = (try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: [.isDirectoryKey, .contentModificationDateKey])) ?? []
        return names.compactMap { entry(folder: $0) }.sorted { $0.date > $1.date }
    }

    /// The recording in `folder`, or nil when the folder is not one (no program file, no manifest, no sources).
    public static func entry(folder: URL) -> StudioRecordingEntry? {
        let fm = FileManager.default
        var isDir: ObjCBool = false
        guard fm.fileExists(atPath: folder.path, isDirectory: &isDir), isDir.boolValue else { return nil }
        let files = (try? fm.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])) ?? []
        let manifestURL = folder.appendingPathComponent("iso.json")
        let manifest = (try? Data(contentsOf: manifestURL)).flatMap { try? JSONDecoder().decode(Manifest.self, from: $0) }
        let programName = manifest?.program ?? files.map(\.lastPathComponent).first { $0.hasPrefix("program.") }
        guard manifest != nil || programName != nil || files.contains(where: { $0.lastPathComponent.hasPrefix("iso-") }) else { return nil }
        var program = programName.map { folder.appendingPathComponent($0) }
        // A program file with nothing in it (the writer failed before the first picture) is no program.
        if let p = program, ((try? p.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) == 0 { program = nil }
        if let p = program, !fm.fileExists(atPath: p.path) { program = nil }
        let size = files.reduce(Int64(0)) { $0 + Int64((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }
        let problems = (manifest?.problems ?? []).map { clean($0, folder: folder) }
        let stopped = problems.first { $0.hasPrefix("recording stopped: ") }.map { String($0.dropFirst("recording stopped: ".count)) }
        return StudioRecordingEntry(
            folder: folder, date: date(of: folder),
            lengthSeconds: manifest.map { Double($0.length_us) / 1e6 },
            programURL: program, sizeBytes: size,
            sourceFiles: files.filter { $0.lastPathComponent.hasPrefix("iso-") && $0.pathExtension == "mp4" }.count,
            // The "stopped" line is the reason; the rest are what else went wrong.
            problems: problems.filter { !$0.hasPrefix("recording stopped: ") }, stoppedReason: stopped, finished: manifest != nil,
            programPictures: manifest?.program_pictures.map(Int.init) ?? StudioRecordingEntry.counts(in: problems)?.drawn,
            programExpected: manifest?.program_expected.map(Int.init) ?? StudioRecordingEntry.counts(in: problems)?.expected)
    }

    private struct Manifest: Decodable { var program: String?; var length_us: Int64; var problems: [String]?; var program_pictures: UInt64?; var program_expected: UInt64? }

    /// "SnapEye Studio 1798146664" is the unix time it started; any other name falls back to the folder's own date.
    static func date(of folder: URL) -> Date {
        if let n = folder.lastPathComponent.split(separator: " ").last.flatMap({ TimeInterval($0) }), n > 1_000_000_000 { return Date(timeIntervalSince1970: n) }
        return (try? folder.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
    }

    /// The engine's text names files by their whole path inside the app's container; the person needs the file's name.
    static func clean(_ text: String, folder: URL) -> String {
        // Any path ending in one of the recording's files ("…/SnapEye Studio 1798146759/iso-cam-back.mp4") becomes the file's name.
        let named = text.replacingOccurrences(of: #"(?:/[^/]+)+/((?:iso-|program)[^/\s]*)"#, with: "$1", options: .regularExpression)
        return named.replacingOccurrences(of: folder.path + "/", with: "").replacingOccurrences(of: folder.path, with: tr("this folder"))
    }

    /// What `recording.last` (the engine's state item) says, for the card shown the moment a recording ends.
    public static func entry(fromLast last: JSONValue) -> StudioRecordingEntry? {
        guard let path = last["folder"]?.string, !path.isEmpty else { return nil }
        let folder = URL(fileURLWithPath: path)
        if var e = entry(folder: folder) {
            if let stopped = last["stopped"]?.string, e.stoppedReason == nil { e.stoppedReason = stopped }
            let extra = (last["problems"]?.array ?? []).compactMap(\.string).map { clean($0, folder: folder) }.filter { !e.problems.contains($0) && !$0.hasPrefix("recording stopped: ") }
            e.problems += extra
            return e
        }
        return StudioRecordingEntry(folder: folder, date: date(of: folder), lengthSeconds: (last["length_us"]?.double).map { $0 / 1e6 }, programURL: nil, sizeBytes: 0, sourceFiles: 0,
                                    problems: (last["problems"]?.array ?? []).compactMap(\.string).map { clean($0, folder: folder) }, stoppedReason: last["stopped"]?.string, finished: true)
    }

    /// Opens the Files app at a folder in this app's Documents (iOS); false where that is not possible.
    @MainActor @discardableResult
    public static func showInFiles(_ folder: URL) -> Bool {
        #if os(iOS)
        guard let url = URL(string: "shareddocuments://" + folder.path.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed)!) else { return false }
        UIApplication.shared.open(url)
        return true
        #else
        NSWorkspace.shared.activateFileViewerSelecting([folder])
        return true
        #endif
    }

    /// Where the files are, in words the person can follow in Files.
    public static var placeText: String { tr("Files > On My iPhone > SnapEye > SnapEye Studio") }
}

/// "Recording saved" the moment a recording ends: how long, how big, where it is, and a button to watch it or find it in Files.
/// It floats over the picture (it takes no room) until it is dismissed. A recording that ended with problems says so, with the reason.
struct StudioRecordingSavedCard: View {
    let entry: StudioRecordingEntry
    let open: () -> Void
    let showInFiles: () -> Void
    let allRecordings: () -> Void
    let dismiss: () -> Void

    private var bad: Bool { entry.status != .complete }
    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            HStack(alignment: .top, spacing: StudioTheme.s1) {
                Image(systemName: bad ? "exclamationmark.triangle.fill" : "checkmark.circle.fill").foregroundStyle(bad ? StudioTheme.liveText : StudioTheme.accent).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(bad ? entry.statusText : tr("Recording saved")).font(StudioTheme.bodyStrong).accessibilityIdentifier("studio-saved-title")
                    Text(entry.detail).studioHelper()
                    if let rate = entry.rateText { Text(rate).studioHelper().accessibilityIdentifier("studio-saved-rate") }
                }
                Spacer(minLength: 0)
                Button(action: dismiss) { Image(systemName: "xmark").font(.system(size: 12, weight: .semibold)) }
                    .buttonStyle(StudioButtonStyle(.quiet, height: 28)).accessibilityLabel(tr("Close")).accessibilityIdentifier("studio-saved-close")
            }
            if let reason = entry.reason { Text(reason).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).lineLimit(6).accessibilityIdentifier("studio-saved-reason") }
            if let d = entry.technicalDetails { StudioProblemDetails(text: d, idPrefix: "studio-saved") }
            Text(trf("It is in %@.", StudioRecordings.placeText)).studioHelper().accessibilityIdentifier("studio-saved-place")
            HStack(spacing: StudioTheme.s1) {
                if entry.programURL != nil { Button(tr("Watch"), action: open).buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight)).accessibilityIdentifier("studio-saved-open") }
                Button(tr("Show in Files"), action: showInFiles).buttonStyle(StudioButtonStyle(.secondary, height: StudioTheme.barButtonHeight)).accessibilityIdentifier("studio-saved-files")
                Button(tr("All recordings"), action: allRecordings).buttonStyle(StudioButtonStyle(.quiet, height: StudioTheme.barButtonHeight)).accessibilityIdentifier("studio-saved-all")
            }
        }
        .padding(StudioTheme.s2)
        .frame(maxWidth: 420, alignment: .leading)
        .background(StudioTheme.surface, in: RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: StudioTheme.rMd, style: .continuous).strokeBorder(bad ? StudioTheme.liveText : StudioTheme.line, lineWidth: 1))
        .shadow(color: .black.opacity(0.35), radius: 12, y: 4)
        .padding(StudioTheme.s2)
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-saved-card")
    }
}

/// The Recordings list reachable from the Studio: every recording folder, newest first, each with what became of it.
public struct StudioRecordingsSheet: View {
    let root: URL?
    @State private var entries: [StudioRecordingEntry] = []
    @State private var playing: StudioRecordingEntry?
    @Environment(\.dismiss) private var dismiss
    public init(root: URL? = StudioRecordings.defaultRoot()) { self.root = root }

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s2) {
                    Text(trf("Studio recordings are kept in %@.", StudioRecordings.placeText)).studioHelper()
                    if entries.isEmpty {
                        Text(tr("No Studio recordings yet. Press Record in the Studio and they are listed here.")).studioHelper().accessibilityIdentifier("studio-recordings-empty")
                    }
                    ForEach(entries) { e in row(e) }
                }
                .padding(StudioTheme.s3).frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(StudioTheme.bg)
            .navigationTitle(tr("Studio recordings")).inlineTitleOnPhone()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(tr("Done")) { dismiss() }.accessibilityIdentifier("studio-recordings-done") } }
        }
        .studioSheet()
        .task { reload() }
        .sheet(item: $playing) { e in StudioRecordingPlayer(entry: e).studioSheet() }
    }

    private func reload() { if let root { entries = StudioRecordings.scan(root: root) } }

    private func row(_ e: StudioRecordingEntry) -> some View {
        StudioCard {
            HStack(alignment: .firstTextBaseline) {
                Text(e.title).font(StudioTheme.bodyStrong)
                Spacer(minLength: StudioTheme.s1)
                Text(e.statusText).font(StudioTheme.helper).foregroundStyle(e.status == .complete ? StudioTheme.muted : StudioTheme.liveText)
            }
            Text(e.detail).studioHelper()
            if let rate = e.rateText { Text(rate).studioHelper().accessibilityIdentifier("studio-recording-rate") }
            if let reason = e.reason { Text(reason).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).lineLimit(8) }
            if let d = e.technicalDetails { StudioProblemDetails(text: d, idPrefix: "studio-recording-" + e.id) }
            HStack(spacing: StudioTheme.s1) {
                if e.programURL != nil { Button(tr("Watch")) { playing = e }.buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight)).accessibilityIdentifier("studio-recording-watch-" + e.id) }
                Button(tr("Show in Files")) { StudioRecordings.showInFiles(e.folder) }.buttonStyle(StudioButtonStyle(.secondary, height: StudioTheme.barButtonHeight)).accessibilityIdentifier("studio-recording-files-" + e.id)
                if let p = e.programURL { ShareLink(item: p) { Label(tr("Share"), systemImage: "square.and.arrow.up") }.buttonStyle(StudioButtonStyle(.quiet, height: StudioTheme.barButtonHeight)) }
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-recording-" + e.id)
    }
}

/// Plays a recording's program file.
struct StudioRecordingPlayer: View {
    let entry: StudioRecordingEntry
    @Environment(\.dismiss) private var dismiss
    /// One player for the life of the sheet. It used to be made inside `body`, and the Studio screen behind the sheet redraws on every
    /// engine update, so the sheet's `body` ran again and again and each run made a new player: playback restarted and stuttered.
    @State private var player: AVPlayer?
    var body: some View {
        NavigationStack {
            Group { if let player { VideoPlayer(player: player) } else { Text(tr("The recording has no program video.")).studioHelper() } }
                .background(Color.black)
                .onAppear {
                    // The sheet opens to watch: the recording plays by itself (a still first frame read as "nothing loaded").
                    if player == nil, let url = entry.programURL { player = AVPlayer(url: url) }
                    player?.play()
                }
                .onDisappear { player?.pause() }
                .navigationTitle(entry.title).inlineTitleOnPhone()
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button(tr("Done")) { dismiss() }.accessibilityIdentifier("studio-recording-player-done") } }
        }
    }
}

private extension View {
    @ViewBuilder func inlineTitleOnPhone() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.inline)
        #else
        self
        #endif
    }
}

/// "Details": the engine's own words for a problem, hidden until asked for.
struct StudioProblemDetails: View {
    let text: String
    let idPrefix: String
    @State private var shown = false
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button(shown ? tr("Hide details") : tr("Details")) { shown.toggle() }
                .buttonStyle(StudioButtonStyle(.quiet, height: 28)).accessibilityIdentifier(idPrefix + "-details")
            if shown { Text(text).font(StudioTheme.helper).foregroundStyle(StudioTheme.muted).textSelection(.enabled).accessibilityIdentifier(idPrefix + "-details-text") }
        }
    }
}
