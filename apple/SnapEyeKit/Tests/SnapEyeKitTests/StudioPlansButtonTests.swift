import Combine
import XCTest
@testable import SnapEyeKit

/// The Plans button in the Studio's top bar: loud enough to find while nothing is held, quiet once a plan is.
@MainActor final class StudioPlansButtonTests: XCTestCase {
    /// A plan proven another way than the App Store (the download Mac build's licence): no picture paywall.
    private final class LicencePlan: StudioPlanProviding {
        @Published var grant = StudioGrant.free
        var options: [StudioPlanOption] { [] }
        var busy: Bool { false }
        var notice: String? { nil }
        var ends: Date? { nil }
        func start(apply: @escaping (String) -> Void) {}
        func loadProducts() async {}
        func purchase(_ option: StudioPlanOption) async {}
        func restore() async {}
        func manage() {}
    }

    func testTheLookFollowsTheGrant() {
        XCTAssertEqual(StudioPlansLook(grant: .free), .offer)
        XCTAssertEqual(StudioPlansLook(grant: StudioGrant(plan: "expired")), .offer, "an ended plan can be bought again")
        for plan in ["active", "trial"] { XCTAssertEqual(StudioPlansLook(grant: StudioGrant(plan: plan)), .held, plan) }
        for id in StudioProducts.all {
            let now = Date(timeIntervalSince1970: 1_800_000_000)
            let end = id == StudioProducts.lifetime ? nil : now.addingTimeInterval(86_400)
            let grant = StudioGrantMapper.grant(from: [StudioEntitlementRecord(productID: id, expirationDate: end)], now: now)
            XCTAssertEqual(StudioPlansLook(grant: grant), .held, "\(id) makes the button quiet")
        }
    }

    func testVoiceOverIsToldWhatThePressDoes() {
        XCTAssertNotEqual(StudioPlansLook.offer.hint, StudioPlansLook.held.hint)
    }

    // MARK: the wiggle

    func testItWigglesOnlyWhileNothingIsHeldAndNoShowIsUnderWay() {
        XCTAssertTrue(StudioPlansWiggle.runs(look: .offer, reduceMotion: false, onAir: false))
        XCTAssertFalse(StudioPlansWiggle.runs(look: .offer, reduceMotion: true, onAir: false), "never with Reduce Motion")
        XCTAssertFalse(StudioPlansWiggle.runs(look: .offer, reduceMotion: false, onAir: true), "never while live or recording")
        for reduceMotion in [false, true] {
            for onAir in [false, true] { XCTAssertFalse(StudioPlansWiggle.runs(look: .held, reduceMotion: reduceMotion, onAir: onAir), "never once paid") }
        }
        let shared = StudioGrant(plan: "active", expiresAt: nil, source: "suite")
        XCTAssertFalse(StudioPlansWiggle.runs(look: StudioPlansLook(grant: shared), reduceMotion: false, onAir: false), "a plan from another app counts")
    }

    func testTheWiggleIsShortAndTheWaitIsLong() {
        XCTAssertEqual(StudioPlansWiggle.wait(sinceLast: nil), .seconds(4), "the first soon after the Studio appears")
        XCTAssertEqual(StudioPlansWiggle.wait(sinceLast: .zero), .seconds(40))
        XCTAssertEqual(StudioPlansWiggle.wait(sinceLast: .seconds(10)), .seconds(30), "opening the Studio again does not bring it sooner")
        XCTAssertEqual(StudioPlansWiggle.wait(sinceLast: .seconds(600)), .seconds(4))
        XCTAssertLessThanOrEqual(StudioPlansWiggle.step * StudioPlansWiggle.turns.count, .seconds(1))
        XCTAssertEqual(StudioPlansWiggle.turns.last, 0, "it ends upright")
    }

    // MARK: the drawing

    /// Twice the area inside `points`.
    private func area(_ points: [CGPoint]) -> CGFloat {
        var sum: CGFloat = 0
        for (i, a) in points.enumerated() {
            let b = points[(i + 1) % points.count]
            sum += a.x * b.y - b.x * a.y
        }
        return abs(sum)
    }

    func testTheFacetsFillTheGemAndNothingLeavesTheTile() {
        let facets = StudioGem.facets.map { area($0.points) }.reduce(0, +)
        XCTAssertEqual(facets, area(StudioGem.outline), accuracy: 0.001, "no gap and no overlap")
        let tile = CGRect(x: 10, y: 20, width: 24, height: 24)
        let gem = StudioGem.path(StudioGem.outline, closed: true, in: tile).boundingRect
        XCTAssertEqual(gem.minX, 13, accuracy: 0.001); XCTAssertEqual(gem.minY, 27.5, accuracy: 0.001)
        XCTAssertEqual(gem.width, 18, accuracy: 0.001); XCTAssertEqual(gem.height, 13, accuracy: 0.001)
        let sparkle = StudioGem.sparkle(in: tile).boundingRect
        XCTAssertTrue(tile.contains(sparkle)); XCTAssertEqual(sparkle.width, 6, accuracy: 0.001, "12 of the 48 units")
    }

    /// The tile is the bar's own surface with the soft accent over it; even the faintest facet stands out from it.
    func testEveryFacetStandsOutFromTheTile() throws {
        func channels(_ role: String) throws -> [Double] {
            let v = try XCTUnwrap(StudioTheme.palette[role])
            return [Double((v >> 16) & 255), Double((v >> 8) & 255), Double(v & 255)].map { $0 / 255 }
        }
        func over(_ top: [Double], _ opacity: Double, _ under: [Double]) -> [Double] { zip(top, under).map { $0 * opacity + $1 * (1 - opacity) } }
        func luminance(_ c: [Double]) -> Double {
            let l = c.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
            return 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
        }
        let tile = over(try channels("accent"), StudioTheme.accentSoftOpacity, try channels("surface2"))
        for facet in StudioGem.facets {
            let contrast = (luminance(over([1, 1, 1], facet.opacity, tile)) + 0.05) / (luminance(tile) + 0.05)
            XCTAssertGreaterThanOrEqual(contrast, 3, "white at \(facet.opacity)")
        }
    }

    func testOnlyAnAppThatSellsThroughTheAppStoreShowsIt() throws {
        let name = "snapeye.test.plans.\(UUID().uuidString)", defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        XCTAssertTrue(StudioPlansLook.isShown(for: StudioPlanStore(defaults: defaults, arguments: [])))
        XCTAssertFalse(StudioPlansLook.isShown(for: LicencePlan()), "the download Mac build keeps its Free preview mark")
        XCTAssertFalse(StudioPlansLook.isShown(for: nil), "a view of another computer's Studio sells nothing")
    }
}
