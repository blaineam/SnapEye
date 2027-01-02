// What SnapEye's paywall shows: its colours, pictures and words. Buying stays in the app's own store (StudioShowcaseStore.swift).
// The pictures are in apple/Paywall/, an asset catalog of both apps.

import SwiftUI
import MillerSuite

extension SuiteShowcaseStyle {
    static let snapeye = SuiteShowcaseStyle(always: .dark, SuiteTheme(background: ["#070A1C", "#0E1440"], surface: "#151B4C", surfaceStroke: "#363B65", accent: ["#5548D9", "#0B7F8C"],
                                  textPrimary: "#ffffff", textSecondary: "#BCC3EE", titleDesign: .standard))
}

extension SuiteShowcaseContent {
    /// `member`: the thank-you card is on the page, so the picture is shorter and is fitted whole above the headline.
    @MainActor static func snapeye(member: Bool = false) -> SuiteShowcaseContent {
        func picture(_ name: String, from: CGFloat = 520) -> AnyViewBox { AnyViewBox(PaywallPicture(narrow: "Paywall-\(name)", wide: "Paywall-\(name)-wide", from: from)) }
        return SuiteShowcaseContent(
            appName: "SnapEye",
            headline: tr("Go live\nlike a studio"),
            subheadline: tr("Put cameras, titles and slides on one stage, then record it or stream it."),
            hero: member ? AnyViewBox(PaywallFittedHero()) : picture("hero"),
            sections: [
                .card(.init(title: tr("Go live from anywhere"),
                            detail: tr("Stream your show, and record it at the same time."),
                            artHeight: 206, art: picture("go-live-from-anywhere"))),
                .pair(.init(title: tr("Record the whole show"), detail: tr("With sound, titles and every switch you make."), artHeight: 168, art: picture("record-the-whole-show", from: 300)),
                      .init(title: tr("Be your own camera"), detail: tr("Send your show to other apps from a Mac."), artHeight: 168, art: picture("be-your-own-camera", from: 300))),
                .card(.init(title: tr("Put it on the big screen"),
                            detail: tr("Send the picture to another display."),
                            artHeight: 196, art: picture("put-it-on-the-big-screen"))),
            ],
            featured: StudioProducts.standalone,
            preselected: StudioProducts.yearly,
            bundlesTitle: tr("Or unlock every app I make"),
            bundles: [
                .init(tier: .suite, title: tr("Miller Suite"), detail: tr("SnapEye and every utility."),
                      art: AnyViewBox(PaywallBundles.wall(.suite, own: "com.blainemiller.snapeye", colors: [Color(red: 0.247, green: 0.420, blue: 1.000), Color(red: 0.059, green: 0.639, blue: 0.780)]))),
                .init(tier: .ultimate, title: tr("Ultimate"), detail: tr("Every app and every game."),
                      art: AnyViewBox(PaywallBundles.wall(.ultimate, own: "com.blainemiller.snapeye", colors: [Color(red: 0.247, green: 0.420, blue: 1.000), Color(red: 0.627, green: 0.169, blue: 0.878)]))),
            ],
            freeNote: tr("Free for everyone: screen recording, screenshots, and building and rehearsing a show."),
            supportNote: [StudioSupportNote.paidThings, StudioSupportNote.text, StudioSupportNote.free].joined(separator: " "),
            termsURL: URL(string: "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/")!,
            privacyURL: URL(string: "https://wemiller.com/privacy/")!)
    }
}
