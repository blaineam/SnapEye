import XCTest
import MillerKit
@testable import SnapEyeKit

final class AboutSectionsTests: XCTestCase {
    func testSnapEyeIsInTheSuiteAndFree() {
        XCTAssertTrue(SuiteApp.all.contains(SuiteApp.snapEye))
        XCTAssertEqual(SuiteApp.snapEye.name, "SnapEye")
        XCTAssertEqual(SuiteApp.snapEye.supportURL, SuiteApp.defaultSupportURL, "free app carries the support row")
        XCTAssertEqual(SuiteApp.snapEye.privacyURL, SuiteApp.defaultPrivacyURL)
    }

    func testFeedbackMailIsAddressedAndCarriesTheVersion() throws {
        let url = try XCTUnwrap(Feedback.mailtoURL(app: .snapEye, kind: .bug, extraContext: SnapEyeAbout.context))
        XCTAssertTrue(url.absoluteString.hasPrefix("mailto:apps@wemiller.com?"))
        XCTAssertTrue(url.absoluteString.contains("SnapEye"))
        XCTAssertTrue(url.absoluteString.contains("Version"))
    }

    func testSupportRowFollowsTheDistributionGate() {
        XCTAssertEqual(SnapEyeAbout.showsSupportRow, Distribution.allowsExternalFundingLinks)
    }

    func testSectionsBuild() {
        _ = SnapEyeAboutSections().body
    }
}
