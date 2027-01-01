import XCTest

/// Fails if anything the App Store needs from the iOS app goes missing or drifts: usage strings, the
/// privacy manifest (in the app and the extension), the app group on both targets, the bundle ids that match
/// the App Store Connect record, background audio, export compliance and the release doc.
final class AppStoreBasicsTests: XCTestCase {
    private var root: URL {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        return url
    }
    private func plist(_ path: String) throws -> [String: Any] {
        let data = try Data(contentsOf: root.appendingPathComponent(path))
        return try XCTUnwrap(PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any], path)
    }
    private func text(_ path: String) throws -> String { try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8) }

    func testUsageStringsAreWrittenForPeople() throws {
        let info = try plist("apple/iOS/Resources/Info.plist")
        for key in ["NSCameraUsageDescription", "NSMicrophoneUsageDescription", "NSPhotoLibraryAddUsageDescription", "NSLocalNetworkUsageDescription", "NSSpeechRecognitionUsageDescription"] {
            let s = try XCTUnwrap(info[key] as? String, "\(key) is missing")
            XCTAssertGreaterThan(s.count, 30, "\(key) should explain why, in a sentence")
            XCTAssertTrue(s.hasPrefix("SnapEye"), key)
        }
        XCTAssertEqual(info["ITSAppUsesNonExemptEncryption"] as? Bool, false)
        // No background mode: nothing in the app continues work with the screen locked, so none is declared (a background mode
        // without a feature behind it is a review finding). Recordings in Documents show in the Files app.
        XCTAssertNil(info["UIBackgroundModes"])
        XCTAssertEqual(info["UIFileSharingEnabled"] as? Bool, true)
        XCTAssertEqual(info["LSSupportsOpeningDocumentsInPlace"] as? Bool, true)
        XCTAssertNotNil(info["CFBundleShortVersionString"]); XCTAssertNotNil(info["CFBundleVersion"])
    }

    func testPrivacyManifestsClaimNoTrackingAndNoCollection() throws {
        let m = try plist("apple/iOS/Resources/PrivacyInfo.xcprivacy")
        XCTAssertEqual(m["NSPrivacyTracking"] as? Bool, false)
        XCTAssertEqual((m["NSPrivacyTrackingDomains"] as? [Any])?.count, 0)
        XCTAssertEqual((m["NSPrivacyCollectedDataTypes"] as? [Any])?.count, 0, "release doc says Data Not Collected")
        let apis = (m["NSPrivacyAccessedAPITypes"] as? [[String: Any]]) ?? []
        var declared: [String: [String]] = [:]
        for a in apis {
            let name = (a["NSPrivacyAccessedAPIType"] as? String ?? "").replacingOccurrences(of: "NSPrivacyAccessedAPICategory", with: "")
            declared[name] = (a["NSPrivacyAccessedAPITypeReasons"] as? [String]) ?? []
        }
        // Boot time: how old a microphone buffer is when it arrives (IOSAudioInputs).
        XCTAssertEqual(declared, ["UserDefaults": ["CA92.1"], "FileTimestamp": ["C617.1"], "SystemBootTime": ["35F9.1"]])
        // The same manifest must ship in both the app and the extension.
        let yml = try text("apple/iOS/project.yml")
        XCTAssertEqual(yml.components(separatedBy: "path: Resources/PrivacyInfo.xcprivacy").count - 1, 2)
    }

    func testAppAndExtensionShareTheAppGroupAndMatchTheStoreRecord() throws {
        for f in ["SnapEye", "SnapEyeBroadcast"] {
            let e = try plist("apple/iOS/Resources/\(f).entitlements")
            XCTAssertEqual(e["com.apple.security.application-groups"] as? [String], ["group.com.blainemiller.snapeye"], f)
        }
        let yml = try text("apple/iOS/project.yml")
        XCTAssertTrue(yml.contains("PRODUCT_BUNDLE_IDENTIFIER: com.blainemiller.snapeye\n"))
        XCTAssertTrue(yml.contains("PRODUCT_BUNDLE_IDENTIFIER: com.blainemiller.snapeye.broadcast\n"))
        XCTAssertTrue(yml.contains("com.apple.broadcast-services-upload"))
        let ext = try plist("apple/iOS/Resources/Broadcast-Info.plist")
        let ns = try XCTUnwrap(ext["NSExtension"] as? [String: Any])
        XCTAssertEqual(ns["NSExtensionPointIdentifier"] as? String, "com.apple.broadcast-services-upload")
        // Versions come from VERSION through scripts/version.sh; the app and extension must read the same ones.
        XCTAssertTrue(yml.contains("MARKETING_VERSION"))
        XCTAssertEqual(yml.components(separatedBy: "CFBundleShortVersionString: $(MARKETING_VERSION)").count - 1, 2)
        XCTAssertEqual(yml.components(separatedBy: "CFBundleVersion: $(CURRENT_PROJECT_VERSION)").count - 1, 2)
    }

    /// Plans are shared only if every app names the same places, and iCloud may be opened only in a build that has its entitlement.
    func testBothAppStoreBuildsCanShareAPlan() throws {
        let mac = "apple/macOS/App/Resources/", groups = "keychain-access-groups"
        let container = "com.apple.developer.icloud-container-identifiers", services = "com.apple.developer.icloud-services"
        for path in ["apple/iOS/Resources/SnapEye.entitlements", mac + "SnapEye.entitlements"] {
            let e = try plist(path)
            XCTAssertEqual(e[groups] as? [String], ["snapeye", "suite", "suite.entitlement"].map { "$(AppIdentifierPrefix)com.blainemiller.\($0)" }, "\(path): the app's own group first")
            XCTAssertEqual(e[container] as? [String], ["iCloud.com.blainemiller.suite"], path)
            XCTAssertEqual(e[services] as? [String], ["CloudKit"], path)
        }
        for path in ["apple/iOS/Resources/Info.plist", mac + "Info.plist"] {
            XCTAssertEqual(try plist(path)["MillerSuiteIdentifier"] as? String, "com.blainemiller.suite", path)
        }
        XCTAssertEqual(try plist("apple/iOS/Resources/Info.plist")["MillerSuiteCloudKit"] as? Bool, true)
        // The ad hoc check build is the store build without what needs a profile; the download build shares nothing this way.
        var store = try plist(mac + "SnapEye.entitlements")
        for key in [groups, container, services] { store[key] = nil }
        XCTAssertEqual(store as NSDictionary, try plist(mac + "SnapEye-AdHoc.entitlements") as NSDictionary)
        XCTAssertNil(try plist(mac + "SnapEye-Direct.entitlements")[groups])
        // The project files that write these plists say the same.
        for yml in [try text("apple/iOS/project.yml"), try text("apple/macOS/project.yml")] { XCTAssertTrue(yml.contains("MillerSuiteIdentifier: com.blainemiller.suite\n")) }
        XCTAssertTrue(try text("apple/iOS/project.yml").contains("com.apple.developer.icloud-container-identifiers: [iCloud.com.blainemiller.suite]"))
        XCTAssertTrue(try text("apple/macOS/project.yml").contains("SNAPEYE_ENTITLEMENTS: SnapEye\n"))
    }

    func testReleaseDocAndIconExist() throws {
        let doc = try text("design/RELEASING-IOS.md")
        for needle in ["App Privacy", "com.blainemiller.snapeye.broadcast", "group.com.blainemiller.snapeye"] {
            XCTAssertTrue(doc.contains(needle), "RELEASING-IOS.md should mention \(needle)")
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent("apple/AppIcon.icon/icon.json").path))
    }

    /// The Mac receiver and the iOS loopback test's host must make the same offer, or the loopback test
    /// would prove nothing about the shipping receiver.
    func testLoopbackHostMirrorsTheMacReceiver() throws {
        let mac = try text("apple/macOS/App/PhoneCameraReceiver.swift")
        let test = try text("apple/iOS/Tests/WebRTCLoopbackTests.swift")
        for needle in [".unifiedPlan", ".recvOnly", "addTransceiver(of: kind", "iceGatheringState"] where mac.contains(needle) == false { XCTFail("receiver changed: \(needle)") }
        XCTAssertTrue(mac.contains("direction = .recvOnly") && test.contains("direction = .recvOnly"))
        XCTAssertTrue(mac.contains("sdpSemantics = .unifiedPlan") && test.contains("sdpSemantics = .unifiedPlan"))
        XCTAssertTrue(mac.contains("RTCDefaultVideoDecoderFactory") && test.contains("RTCDefaultVideoDecoderFactory"))
        XCTAssertTrue(mac.contains("PhoneCode.encode(SessionDescription(type: .offer") && test.contains("PhoneCode.encode(.init(type: .offer"))
    }
}
