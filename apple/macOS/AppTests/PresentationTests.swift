import XCTest
import SnapEyeKit
@testable import SnapEye

@MainActor
final class PresentationTests: XCTestCase {
    func testTestCardRendersBothFeedsAtTheAskedSize() throws {
        let src = TestCardFrameSource()
        for feed in PresentationFeed.allCases {
            let img = try XCTUnwrap(src.frame(for: feed, pixelSize: .init(width: 640, height: 360)))
            XCTAssertEqual(img.width, 640); XCTAssertEqual(img.height, 360)
        }
        let a = try XCTUnwrap(src.frame(for: .main, pixelSize: .init(width: 64, height: 36))?.dataProvider?.data)
        let b = try XCTUnwrap(src.frame(for: .stage, pixelSize: .init(width: 64, height: 36))?.dataProvider?.data)
        XCTAssertNotEqual(a as Data, b as Data, "audience and stage pictures differ")
    }

    func testAssigningADisplayOpensAWindowAndRemovingClosesIt() throws {
        let c = PresentationController()
        c.refresh()
        let d = try XCTUnwrap(c.model.displays.first, "the runner has at least one screen")
        c.assign(.main, to: d.id)
        XCTAssertEqual(c.openWindowCount, 1)
        c.assign(nil, to: d.id)
        XCTAssertEqual(c.openWindowCount, 0)
    }
}
