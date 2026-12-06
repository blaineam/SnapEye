import Foundation
import CoreGraphics

/// Which picture an output shows (the names match the Studio protocol's output feeds).
public enum PresentationFeed: String, Codable, CaseIterable, Sendable {
    case main      // what the audience sees
    case stage     // what the speaker or band sees (next slide, notes, clock)
}

/// One screen the system reports: a physical monitor, a projector or an AirPlay display.
public struct PresentationDisplay: Equatable, Identifiable, Sendable {
    public let id: String
    public var name: String
    public var size: CGSize
    public var isBuiltIn: Bool
    public var isAirPlay: Bool
    public init(id: String, name: String, size: CGSize, isBuiltIn: Bool = false, isAirPlay: Bool = false) {
        self.id = id; self.name = name; self.size = size; self.isBuiltIn = isBuiltIn; self.isAirPlay = isAirPlay
    }
}

/// Where slide and stage pictures come from. The Studio engine (through its bridge) or a test implements it;
/// the output windows only ever pull pictures through this, so the Apple apps need no knowledge of the slide model.
public protocol PresentationFrameSource: AnyObject {
    /// The newest picture for a feed at about this size in pixels, or nil when there is nothing to show yet.
    func frame(for feed: PresentationFeed, pixelSize: CGSize) -> CGImage?
}

/// Which displays show which feed. Pure logic (no UIKit or AppKit) so both apps and the tests share it.
public final class PresentationOutputModel: ObservableObject {
    @Published public private(set) var displays: [PresentationDisplay] = []
    @Published public private(set) var assignments: [String: PresentationFeed] = [:]
    @Published public private(set) var identifying: String?

    public init() {}

    /// Replace the list the system reports. Assignments for displays that went away are dropped (an unplugged
    /// projector must not keep a feed), and ones that stay keep theirs.
    public func update(displays new: [PresentationDisplay]) {
        displays = new
        let ids = Set(new.map(\.id))
        assignments = assignments.filter { ids.contains($0.key) }
        if let i = identifying, !ids.contains(i) { identifying = nil }
    }

    /// Put a feed on a display, or take it off with nil. The audience feed lives on one display at a time
    /// (a second projector for the same picture is allowed through `assign` on the other display with the same feed
    /// only when `allowDuplicates`), so choosing it somewhere else moves it.
    public func assign(_ feed: PresentationFeed?, to displayID: String, allowDuplicates: Bool = false) {
        guard displays.contains(where: { $0.id == displayID }) else { return }
        guard let feed else { assignments[displayID] = nil; return }
        if feed == .main, !allowDuplicates { assignments = assignments.filter { $0.value != .main } }
        assignments[displayID] = feed
    }

    public func feed(on displayID: String) -> PresentationFeed? { assignments[displayID] }
    public func displays(showing feed: PresentationFeed) -> [PresentationDisplay] {
        displays.filter { assignments[$0.id] == feed }
    }

    /// Flash a display's number or name so the operator knows which physical screen it is.
    public func identify(_ displayID: String?) { identifying = displayID }

    /// The display to suggest first for the audience: an AirPlay or external one, never the built-in screen
    /// the operator is using, and nil when there is only the built-in screen.
    public var suggestedAudienceDisplay: PresentationDisplay? {
        displays.first { $0.isAirPlay } ?? displays.first { !$0.isBuiltIn }
    }

    /// One line for the settings page.
    public var summary: String {
        guard !displays.isEmpty else { return tr("No displays found") }
        let shown = assignments.count
        if shown == 0 { return suggestedAudienceDisplay == nil ? tr("Only this screen is available") : tr("Not showing on any display") }
        return shown == 1 ? tr("Showing on 1 display") : trf("Showing on %lld displays", shown)
    }
}
