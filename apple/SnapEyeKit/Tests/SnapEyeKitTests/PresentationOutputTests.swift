import XCTest
@testable import SnapEyeKit

final class PresentationOutputTests: XCTestCase {
    let built = PresentationDisplay(id: "1", name: "Built-in", size: .init(width: 1512, height: 982), isBuiltIn: true)
    let proj = PresentationDisplay(id: "2", name: "Projector", size: .init(width: 1920, height: 1080))
    let tv = PresentationDisplay(id: "3", name: "Living Room TV", size: .init(width: 1920, height: 1080), isAirPlay: true)

    func model() -> PresentationOutputModel { let m = PresentationOutputModel(); m.update(displays: [built, proj, tv]); return m }

    func testAudienceFeedMovesInsteadOfDuplicating() {
        let m = model()
        m.assign(.main, to: "2"); m.assign(.main, to: "3")
        XCTAssertNil(m.feed(on: "2")); XCTAssertEqual(m.feed(on: "3"), .main)
        m.assign(.main, to: "2", allowDuplicates: true)
        XCTAssertEqual(m.displays(showing: .main).map(\.id).sorted(), ["2", "3"])
    }
    func testStageAndAudienceCoexist() {
        let m = model(); m.assign(.main, to: "3"); m.assign(.stage, to: "1")
        XCTAssertEqual(m.displays(showing: .stage).first?.id, "1")
        XCTAssertEqual(m.summary, "Showing on 2 displays")
    }
    func testUnpluggedDisplayDropsItsAssignment() {
        let m = model(); m.assign(.main, to: "2"); m.assign(.stage, to: "1"); m.identify("2")
        m.update(displays: [built, tv])
        XCTAssertNil(m.feed(on: "2")); XCTAssertEqual(m.feed(on: "1"), .stage); XCTAssertNil(m.identifying)
    }
    func testUnknownDisplayIsIgnoredAndNilClears() {
        let m = model(); m.assign(.main, to: "99"); XCTAssertTrue(m.assignments.isEmpty)
        m.assign(.stage, to: "1"); m.assign(nil, to: "1"); XCTAssertTrue(m.assignments.isEmpty)
    }
    func testSuggestionPrefersAirPlayThenExternalNeverBuiltIn() {
        let m = model(); XCTAssertEqual(m.suggestedAudienceDisplay?.id, "3")
        m.update(displays: [built, proj]); XCTAssertEqual(m.suggestedAudienceDisplay?.id, "2")
        m.update(displays: [built]); XCTAssertNil(m.suggestedAudienceDisplay)
        XCTAssertEqual(m.summary, "Only this screen is available")
        m.update(displays: []); XCTAssertEqual(m.summary, "No displays found")
    }
}
