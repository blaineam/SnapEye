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
        Screen("Present") {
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
                HStack {
                    Button("Previous") { model.previous() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("slide-previous")
                    Button("Next") { model.next() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("slide-next")
                }
                HStack {
                    if model.presenting {
                        Button("Stop") { model.stop() }.buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("present-stop")
                        Button(model.blanked ? tr("Show") : tr("Blank")) { model.toggleBlank() }.buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("slide-blank")
                    } else {
                        Button("Present") { model.start() }.buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("present-start")
                    }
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

    static let deckTypes: [UTType] = [.pdf, .json, UTType(filenameExtension: "pptx") ?? .data]
}

/// With no second screen the slide covers this device's own screen; a double tap ends it.
struct ThisScreenOverlay: View {
    @ObservedObject var model: PresentationModel
    var body: some View {
        if model.target == .thisScreen {
            AudienceView(model: model)
                .onTapGesture(count: 2) { model.stop() }
                .accessibilityIdentifier("audience-fullscreen")
                .transition(.opacity)
        }
    }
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
        let root = UIHostingController(rootView: AudienceView(model: model))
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
