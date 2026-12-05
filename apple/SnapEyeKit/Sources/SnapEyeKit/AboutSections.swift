import SwiftUI
import MillerKit

/// The suite's feedback, rate, support and other-apps rows, for any Settings screen.
/// One view for the Mac Settings window and the iPhone/iPad settings sheet, so the
/// wording, localisation (nine languages, from MillerKit) and test ids never drift.
///
/// "Support Future Development" is a donation link; MillerKit hides it in App Store and
/// TestFlight builds by itself (Guideline 3.1.1), so there is no per-app flag to forget.
public struct SnapEyeAboutSections: View {
    public init() {}

    public var body: some View {
        Group {
            SupportSection(app: .snapEye, extraContext: SnapEyeAbout.context)
            LoveThisAppSection(app: .snapEye)
            Section {
                LabeledContent("Version", value: SnapEyeAbout.versionString)
                    .accessibilityIdentifier("settings-version")
                Link("Privacy Policy", destination: SuiteApp.snapEye.privacyURL)
                    .accessibilityIdentifier("settings-privacy")
            }
        }
    }
}

public enum SnapEyeAbout {
    /// App state attached to every feedback email.
    public static var context: [String: String] {
        ["Version": versionString]
    }

    public static var versionString: String {
        let b = Bundle.main
        let v = b.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let n = b.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        return "\(v) (\(n))"
    }

    /// Whether the donation row is shown in this build (false for App Store / TestFlight).
    public static var showsSupportRow: Bool {
        SuiteApp.snapEye.supportURL != nil && Distribution.allowsExternalFundingLinks
    }
}
