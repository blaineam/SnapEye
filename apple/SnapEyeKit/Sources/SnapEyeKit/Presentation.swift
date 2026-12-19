import Foundation
#if canImport(Combine)
import Combine
#endif

/// One picture for the audience: encoded PNG or JPEG bytes (what `studio-slides` renders) plus what the
/// operator needs to know about it. The Rust engine (or a native drawing of the slide model) pushes these in.
public struct SlideFrame: Equatable, Sendable {
    public var id: Int
    public var image: Data
    public var title: String
    public init(id: Int, image: Data, title: String = "") { self.id = id; self.image = image; self.title = title }
}

/// What the operator's own screen shows beside the controls (stage display): where we are and what is next.
public struct StageInfo: Equatable, Sendable {
    public var index: Int
    public var count: Int
    public var title: String
    public var next: String?
    public var notes: String
    public init(index: Int, count: Int, title: String, next: String? = nil, notes: String = "") {
        self.index = index; self.count = count; self.title = title; self.next = next; self.notes = notes
    }
    public var progress: String { count > 0 ? trf("%lld of %lld", index + 1, count) : tr("No slides") }
}

/// Something that supplies slides and answers the operator's buttons. The shared slide engine implements it;
/// `SampleDeck` stands in until then so the output path can be built and tested on its own.
public protocol SlideSource: AnyObject {
    var count: Int { get }
    func frame(at index: Int) -> SlideFrame?
    func stage(at index: Int) -> StageInfo
}

/// Where the audience picture goes right now.
public enum PresentationTarget: Equatable, Sendable {
    /// Nothing is presenting.
    case off
    /// A second screen (AirPlay as an external display, HDMI) shows the slide; the phone keeps the controls.
    case externalDisplay(name: String)
    /// No second screen (or AirPlay is mirroring): the slide fills this device's own screen.
    case thisScreen
}

/// The presentation output's logic, kept free of UIKit so it is unit-tested: external screens come and go,
/// the operator moves through slides, blanks the picture, and the model says what each output shows.
@MainActor
public final class PresentationModel: ObservableObject {
    @Published public private(set) var index = 0
    @Published public private(set) var presenting = false
    @Published public private(set) var blanked = false
    @Published public private(set) var externalScreens: [String] = []
    @Published public private(set) var routeIsMirroring = false
    public private(set) var source: SlideSource?

    public init(source: SlideSource? = nil) { self.source = source }

    public func use(_ source: SlideSource) { self.source = source; index = 0; blanked = false }

    public var count: Int { source?.count ?? 0 }
    public var hasSlides: Bool { count > 0 }

    /// Asked before the slide goes to a second screen: the Studio plan's gate (`pres_output` on). `pressed` is true when the
    /// person pressed Present (a refusal then opens the paywall) and false when a screen connected during the show (refused, the
    /// slide stays on this device). Presenting on this device's own screen is free and never asks.
    public var secondScreenGate: @MainActor (_ pressed: Bool) -> Bool = { _ in true }
    /// Whether the second screen may show the slide in this show. Once allowed it stays for the show: a plan that lapses never
    /// blanks a screen that is showing.
    @Published public private(set) var secondScreenAllowed = true

    public var target: PresentationTarget {
        guard presenting, hasSlides else { return .off }
        if let name = externalScreens.first, secondScreenAllowed { return .externalDisplay(name: name) }
        return .thisScreen
    }

    /// The picture the audience sees: nothing while blanked or when not presenting.
    public var audienceFrame: SlideFrame? {
        guard presenting, !blanked else { return nil }
        return source?.frame(at: index)
    }
    public var stage: StageInfo { source?.stage(at: index) ?? StageInfo(index: 0, count: 0, title: "") }

    /// What the operator's view should say about the output, in plain words.
    public var statusText: String {
        switch target {
        case .off: return hasSlides ? tr("Ready") : tr("No slides")
        case .externalDisplay(let name): return blanked ? trf("Blank on %@", name) : trf("On %@", name)
        case .thisScreen: return blanked ? tr("Blank on this screen") : routeIsMirroring ? tr("Mirroring this screen") : tr("On this screen")
        }
    }

    /// Start the show. With a second screen connected this asks the Studio plan first; refused, nothing starts (the paywall opens).
    public func start() {
        guard hasSlides else { return }
        if !presenting, !externalScreens.isEmpty {
            guard secondScreenGate(true) else { return }
            secondScreenAllowed = true
        }
        presenting = true; blanked = false
    }
    public func stop() { presenting = false; blanked = false; secondScreenAllowed = true }
    public func next() { if index + 1 < count { index += 1 } }
    public func previous() { if index > 0 { index -= 1 } }
    public func go(to i: Int) { if (0..<max(count, 1)).contains(i) { index = i } }
    public func toggleBlank() { blanked.toggle() }

    // Display and route events from the system.
    public func externalScreenConnected(_ name: String) {
        guard !externalScreens.contains(name) else { return }
        // A screen arriving during a show is a new output: asked quietly; refused, the slide stays on this device.
        if presenting, externalScreens.isEmpty { secondScreenAllowed = secondScreenGate(false) }
        externalScreens.append(name)
    }
    public func externalScreenDisconnected(_ name: String) { externalScreens.removeAll { $0 == name } }
    public func routeChanged(mirroring: Bool) { routeIsMirroring = mirroring }
}

/// A few generated slides so the output works before any real deck is loaded (and for tests).
public final class SampleDeck: SlideSource {
    public let titles: [String]
    public init(titles: [String] = ["Welcome", "How SnapEye presents", "Thank you"]) { self.titles = titles }
    public var count: Int { titles.count }
    public func frame(at index: Int) -> SlideFrame? {
        guard titles.indices.contains(index) else { return nil }
        // The audience view draws the title itself; the bytes can stay empty for a text-only sample.
        return SlideFrame(id: index, image: Data(), title: titles[index])
    }
    public func stage(at index: Int) -> StageInfo {
        guard titles.indices.contains(index) else { return StageInfo(index: 0, count: 0, title: "") }
        return StageInfo(index: index, count: titles.count, title: titles[index],
                         next: titles.indices.contains(index + 1) ? titles[index + 1] : nil, notes: "")
    }
}
