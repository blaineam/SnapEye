import SwiftUI
import AVKit
import UIKit
import SnapEyeKit
import UniformTypeIdentifiers

/// The system AirPlay route picker. The button is the OS's own; choosing a receiver is the OS's job.
struct AirPlayPicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView()
        v.prioritizesVideoDevices = true
        v.tintColor = UIColor(SE.accent)
        v.isAccessibilityElement = true
        v.accessibilityLabel = "AirPlay"
        v.accessibilityIdentifier = "airplay-picker"
        return v
    }
    func updateUIView(_ v: AVRoutePickerView, context: Context) {}
}

/// What the audience sees: the slide, or black while blanked. Used on this screen and on an external display.
struct AudienceView: View {
    @ObservedObject var model: PresentationModel
    var body: some View {
        ZStack {
            Color.black
            if let f = model.audienceFrame {
                if let ui = UIImage(data: f.image), !f.image.isEmpty {
                    Image(uiImage: ui).resizable().scaledToFit().accessibilityLabel(f.title)
                } else {
                    Text(f.title).font(.system(size: 64, weight: .bold)).foregroundStyle(.white)
                        .multilineTextAlignment(.center).padding(48).minimumScaleFactor(0.3)
                        .accessibilityIdentifier("audience-title")
                }
            }
        }
        .ignoresSafeArea()
    }
}

struct PresentScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @ObservedObject var model: PresentationModel
    @State private var picking = false

    var body: some View {
        // With an AirPlay or HDMI screen this device is the presenter: current and next slide, notes, clock, thumbnails, controls.
        if case .externalDisplay = model.target { PresenterView(model: model).background(SE.bg).accessibilityIdentifier("presenter") }
        else { setUp }
    }

    var setUp: some View {
        Screen("Present", settings: false) {
            SECard {
                HStack {
                    StatusPill(text: model.statusText, tone: model.presenting ? .ok : .idle)
                    Spacer()
                    AirPlayPicker().frame(width: 44, height: 44)
                }
                Text("Choose an Apple TV or other AirPlay screen. The slide goes there as a second screen, and this device keeps the controls. With no second screen, the slide fills this one.")
                    .font(.footnote).foregroundStyle(SE.muted)
            }
            SECard {
                HStack {
                    Text(env.deckName).font(.headline).accessibilityIdentifier("deck-name")
                    Spacer()
                    Button("Open deck") { picking = true }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("open-deck")
                }
                if let e = env.deckError { Text(e).font(.footnote).foregroundStyle(SE.rec).accessibilityIdentifier("deck-error") }
                Text(model.stage.title.isEmpty ? tr("No slides") : model.stage.title)
                    .font(.title2.weight(.semibold)).accessibilityIdentifier("stage-title")
                Text(model.stage.progress).foregroundStyle(SE.muted).accessibilityIdentifier("stage-progress")
                if let n = model.stage.next { Text("Next: \(n)").foregroundStyle(SE.muted).accessibilityIdentifier("stage-next") }
                if !model.stage.notes.isEmpty {
                    Text(model.stage.notes).font(.callout).padding(10).frame(maxWidth: .infinity, alignment: .leading)
                        .background(SE.surface2, in: RoundedRectangle(cornerRadius: SE.rSm)).accessibilityIdentifier("stage-notes")
                }
                if model.hasSlides { DeckThumbnails(model: model, style: .strip) }
                HStack {
                    Button("Previous") { model.previous() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("slide-previous")
                    Button("Next") { model.next() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("slide-next")
                }
                HStack {
                    if model.presenting {
                        Button("Stop") { model.stop() }.buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("present-stop")
                        Button(model.blanked ? tr("Show") : tr("Blank")) { model.toggleBlank() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("slide-blank")
                    } else {
                        // With a second screen connected the slide goes there, which is part of the Studio plan: the same lock as Go
                        // Live, and pressing it then opens the paywall. On this device's own screen it is free.
                        Button { model.start() } label: { StudioPaidLabel("Present", locked: secondScreenLocked) }
                            .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("present-start")
                    }
                }
                if !model.externalScreens.isEmpty {
                    Text(StudioPaidLabel.note).font(.footnote).foregroundStyle(SE.muted).accessibilityIdentifier("present-paid-note")
                }
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: Self.deckTypes) { result in
            switch result {
            case .success(let url): env.openDeck(url: url)
            case .failure(let e): env.deckError = e.localizedDescription
            }
        }
    }

    private var secondScreenLocked: Bool {
        !model.externalScreens.isEmpty && env.studio.model.state.entitlement?.isLocked("live") == true
    }

    static let deckTypes: [UTType] = [.pdf, .json, UTType(filenameExtension: "pptx") ?? .data]
}

/// Hidden buttons that carry the keyboard commands of a Bluetooth keyboard or presenter clicker, on this device and with a second screen.
struct PresentKeys: View {
    @ObservedObject var model: PresentationModel
    var body: some View {
        ZStack {
            ForEach(Self.next, id: \.self) { k in Button("") { model.next() }.keyboardShortcut(k, modifiers: []) }
            ForEach(Self.previous, id: \.self) { k in Button("") { model.previous() }.keyboardShortcut(k, modifiers: []) }
            Button("") { model.toggleBlank() }.keyboardShortcut("b", modifiers: [])
            Button("") { model.stop() }.keyboardShortcut(.escape, modifiers: [])
        }
        .opacity(0).allowsHitTesting(false).accessibilityHidden(true)
    }
    static let next: [KeyEquivalent] = [.rightArrow, .downArrow, .space, .pageDown, .return]
    static let previous: [KeyEquivalent] = [.leftArrow, .upArrow, .pageUp, .delete]
}

/// With no second screen the slide covers this device's own screen. The edges of the slide step through the deck, so do swipes;
/// a tap in the middle shows a control strip for a few seconds. A double tap still ends the show.
struct ThisScreenOverlay: View {
    @ObservedObject var model: PresentationModel
    @State private var strip = false
    @State private var hideTask: Task<Void, Never>?

    var body: some View {
        ZStack {
            // With a second screen the shared PresenterView has the keys; on this screen these buttons do.
            if model.target == .thisScreen { PresentKeys(model: model) }
            if model.target == .thisScreen {
                GeometryReader { geo in
                    ZStack(alignment: .bottom) {
                        // The gestures sit on the slide only, so a tap on the strip's buttons reaches the buttons.
                        AudienceView(model: model).accessibilityIdentifier("audience-fullscreen")
                            .contentShape(Rectangle())
                            .gesture(SpatialTapGesture(count: 2).onEnded { _ in model.stop() }
                                .exclusively(before: SpatialTapGesture().onEnded { tap in
                                    let x = tap.location.x / max(geo.size.width, 1)
                                    if x > 0.65 { model.next(); showStrip(false) } else if x < 0.35 { model.previous(); showStrip(false) } else { showStrip(!strip) }
                                }))
                            .simultaneousGesture(DragGesture(minimumDistance: 30).onEnded { d in
                                if d.translation.width < -40 { model.next() } else if d.translation.width > 40 { model.previous() }
                            })
                        if strip { controlStrip.padding(.bottom, 28).transition(.move(edge: .bottom).combined(with: .opacity)) }
                    }
                }
                .transition(.opacity)
                .onAppear { UIApplication.shared.isIdleTimerDisabled = true }
                .onDisappear { UIApplication.shared.isIdleTimerDisabled = false; hideTask?.cancel() }
            }
        }
        .animation(.easeOut(duration: 0.2), value: strip)
    }

    func showStrip(_ on: Bool) {
        strip = on; hideTask?.cancel()
        if on { hideTask = Task { try? await Task.sleep(for: .seconds(4)); if !Task.isCancelled { strip = false } } }
    }

    var controlStrip: some View {
        HStack(spacing: 18) {
            Button { model.previous(); showStrip(true) } label: { Image(systemName: "chevron.left") }
                .accessibilityLabel("Previous slide").accessibilityIdentifier("overlay-previous")
            Text(model.stage.progress).font(.subheadline.monospacedDigit()).accessibilityIdentifier("overlay-progress")
            Button { model.next(); showStrip(true) } label: { Image(systemName: "chevron.right") }
                .accessibilityLabel("Next slide").accessibilityIdentifier("overlay-next")
            Button { model.toggleBlank(); showStrip(true) } label: { Image(systemName: model.blanked ? "eye" : "eye.slash") }
                .accessibilityLabel(model.blanked ? "Show the slide" : "Blank the screen").accessibilityIdentifier("overlay-blank")
            Button { model.stop() } label: { Image(systemName: "xmark.circle.fill") }
                .accessibilityLabel("End the show").accessibilityIdentifier("overlay-end")
        }
        .font(.title3).foregroundStyle(.white).padding(.horizontal, 22).frame(minHeight: 52)
        .background(.ultraThinMaterial, in: Capsule()).overlay(Capsule().stroke(.white.opacity(0.2)))
        .environment(\.colorScheme, .dark)
    }
}

/// The slide on a second screen, or black while the Studio plan has not allowed the second screen in this show.
struct SecondScreenAudience: View {
    @ObservedObject var model: PresentationModel
    var body: some View { if model.secondScreenAllowed { AudienceView(model: model) } else { Color.black.ignoresSafeArea() } }
}

/// Second-screen scenes (AirPlay as an external display, HDMI): the slide goes there, never the controls.
final class AppDelegate: NSObject, UIApplicationDelegate {
    static var presentation: PresentationModel?
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let c = UISceneConfiguration(name: nil, sessionRole: session.role)
        if session.role == .windowExternalDisplayNonInteractive { c.delegateClass = ExternalSceneDelegate.self }
        return c
    }
}

final class ExternalSceneDelegate: NSObject, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let ws = scene as? UIWindowScene, let model = AppDelegate.presentation else { return }
        let w = UIWindow(windowScene: ws)
        let root = UIHostingController(rootView: SecondScreenAudience(model: model))
        w.rootViewController = root
        w.isHidden = false
        window = w
        // The engine's own slide output for this screen draws over the native audience view once the operator turns it on.
        Task { @MainActor in _ = ExternalScreens.connect(ws, host: root.view) }
        let name = ws.screen.description
        Task { @MainActor in model.externalScreenConnected(name) }
        scene.session.userInfo = ["screen": name]
    }
    func sceneDidDisconnect(_ scene: UIScene) {
        let name = (scene.session.userInfo?["screen"] as? String) ?? ""
        let model = AppDelegate.presentation
        Task { @MainActor in model?.externalScreenDisconnected(name); ExternalScreens.disconnect(scene) }
        window = nil
    }
}
