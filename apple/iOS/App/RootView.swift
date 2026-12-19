import SwiftUI
import SnapEyeKit

struct RootView: View {
    @EnvironmentObject var env: AppEnvironment
    private let onMac = ProcessInfo.processInfo.isiOSAppOnMac
    /// On an iPhone or iPad the camera screen is drawn over the whole window, above the tab bar, with its own strip of the
    /// screens (design/CAMERA-SCREEN.md 1.4, plan 2). It stays out of the tab view so the bar can never float over the picture;
    /// its state lives in `env.camera`, so a stream runs on while another screen is open. On a Mac the sidebar is beside the
    /// picture, so the camera screen is an ordinary tab there.
    private var cameraOnTop: Bool { env.tab == .camera && !onMac }
    /// UI tests only (`-SNAPEYE_UITEST -SNAPEYE_WINDOW 375x667`): the app is laid out in a window of this size in the middle of the screen, so
    /// the smallest phones, and an iPad window shrunk by Split View or Stage Manager, are checked on the simulators there are.
    static let testWindow: CGSize? = {
        let a = ProcessInfo.processInfo.arguments
        guard a.contains("-SNAPEYE_UITEST"), let i = a.firstIndex(of: "-SNAPEYE_WINDOW"), i + 1 < a.count else { return nil }
        let p = a[i + 1].split(separator: "x").compactMap { Double($0) }
        return p.count == 2 ? CGSize(width: p[0], height: p[1]) : nil
    }()

    var body: some View {
        if let size = Self.testWindow {
            screens.frame(width: size.width, height: size.height).clipped()
                .frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.black).ignoresSafeArea()   // centred on the whole screen, not on what the status bar leaves
        } else { screens }
    }

    var screens: some View {
        ZStack {
            tabs
                .accessibilityHidden(cameraOnTop)
            if cameraOnTop {
                CameraScreen(model: env.camera)
                    .preferredColorScheme(.dark)
                    .transition(.opacity)
            }
        }
        .overlay { CameraDimLayer(camera: env.camera) }
        // One dark app: the camera, Studio and About are dark, so Remote and Capture are too (going from the camera to them is a change of
        // mode, not of look).
        .preferredColorScheme(.dark)
        .onChange(of: env.tab) { _, t in if t != .camera { env.camera.screen(visible: false) } }
    }

    var tabs: some View {
        TabView(selection: $env.tab) {
            SwiftUI.Tab("Camera", systemImage: "iphone.rear.camera", value: AppTab.camera) {
                if onMac { CameraScreen(model: env.camera, strip: false) }
                else { StudioTheme.picture.ignoresSafeArea().toolbarVisibility(.hidden, for: .tabBar) }
            }
            SwiftUI.Tab("Remote", systemImage: "dot.radiowaves.left.and.right", value: AppTab.remote) { RemoteScreen() }
            // Capture is the iPhone's screen recorder (the system broadcast picker); on a Mac the Mac has its own screen capture,
            // and this app's Studio records the program, so the tab would only be clutter there.
            if !ProcessInfo.processInfo.isiOSAppOnMac {
                SwiftUI.Tab("Capture", systemImage: "record.circle", value: AppTab.capture) { CaptureScreen() }
            }
            SwiftUI.Tab("Studio", systemImage: "slider.horizontal.3", value: AppTab.studio) { StudioHub() }
        }
        .tabViewStyle(.sidebarAdaptable)
        .defaultAdaptableTabBarPlacement(ProcessInfo.processInfo.isiOSAppOnMac ? .sidebar : .tabBar)   // an iPad opens with the bar, not the sidebar: Studio needs the width (the sidebar is one tap away)
        .background(SE.bg)
        .overlay { ThisScreenOverlay(model: env.presentation) }
    }
}

/// Shared screen frame: title, scroll, readable width on iPad.
struct Screen<Content: View>: View {
    let title: LocalizedStringKey
    let content: Content
    /// `settings: false` for a screen shown inside another that already has the About button (Slides inside Studio): one per page.
    let settings: Bool
    init(_ title: LocalizedStringKey, settings: Bool = true, @ViewBuilder _ content: () -> Content) { self.title = title; self.settings = settings; self.content = content() }
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) { content }
                    .frame(maxWidth: 640)
                    .padding(16)
                    .frame(maxWidth: .infinity)
            }
            .background(SE.bg)
            .navigationTitle(title)
            .toolbar { if settings { ToolbarItem(placement: .topBarTrailing) { SettingsButton() } } }
        }
    }
}

/// The About button (support, feedback, version, privacy; there are no settings to set, so it is not a gear) as a sheet, which is a form-sheet panel on iPad.
struct SettingsButton: View {
    /// On the camera's picture: a glass circle, so it reads on any picture.
    var glass = false
    @State private var open = false
    var body: some View {
        Button { open = true } label: {
            if glass {
                Image(systemName: "info.circle").font(.system(size: 18, weight: .medium)).foregroundStyle(StudioTheme.text)
                    .frame(width: 44, height: 44)
                    .background(.ultraThinMaterial, in: Circle())
                    .overlay(Circle().strokeBorder(StudioTheme.glassLine, lineWidth: 1))
            } else {
                Image(systemName: "info.circle").frame(minWidth: 44, minHeight: 44)
            }
        }
            .accessibilityLabel("About and support").accessibilityIdentifier("open-settings")
            .sheet(isPresented: $open) { SettingsView() }
    }
}

struct SettingsView: View {
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            Form { SnapEyeAboutSections() }
                .accessibilityIdentifier("settings-form")
                .navigationTitle("About")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.accessibilityIdentifier("settings-done") } }
        }
        .preferredColorScheme(.dark)
    }
}

struct StatusPill: View {
    let text: String
    var tone: Tone = .idle
    enum Tone { case idle, ok, rec }
    var body: some View {
        HStack(spacing: 8) {
            Circle().fill(color).frame(width: 8, height: 8)
            Text(LocalizedStringKey(text)).font(.subheadline.weight(.semibold)).monospacedDigit()
        }
        .padding(.vertical, 6).padding(.horizontal, 12)
        .background(tone == .idle ? AnyShapeStyle(SE.surface) : AnyShapeStyle(color.opacity(0.14)), in: Capsule())
        .overlay(Capsule().stroke(tone == .idle ? SE.line : .clear))
        .foregroundStyle(tone == .idle ? SE.text : color)
        .accessibilityIdentifier("status")
    }
    var color: Color { tone == .ok ? SE.ok : tone == .rec ? SE.rec : SE.muted }
}

/// Live Studio and the slide presenter behind one tab.
struct StudioHub: View {
    @EnvironmentObject var env: AppEnvironment
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    /// A phone on its side gives the Studio every point it can: the Studio/Slides row is not drawn over it, and the Studio's own rail
    /// menu ("Go to") carries Slides and About instead (design/STUDIO-PHONE-PANELS.md 4). The row stays on Slides, which has no rail
    /// to carry the way back, and in every upright layout and on iPad.
    private var rowShown: Bool { verticalSizeClass != .compact || env.studioPane == .slides }
    var body: some View {
        Group {
            switch env.studioPane {
            case .live: StudioScreen(controller: env.studio)
            case .slides: PresentScreen(model: env.presentation)
            }
        }
        // Present refused on a second screen (from this pane or the Studio's slide panel): the Studio's own paywall.
        .sheet(item: $env.presentPaywall) { StudioPaywallSheet(store: env.studio.plan, request: $0) }
        // An inset, not a row in a stack: the system's top bar (the tab bar on a Mac or iPad) keeps its own room and nothing overlaps it.
        .safeAreaInset(edge: .top, spacing: 0) {
            if rowShown { HStack(spacing: 4) {
                Picker("Studio", selection: $env.studioPane) {
                    Text("Studio").tag(StudioPane.live).accessibilityIdentifier("pane-studio")
                    Text("Slides").tag(StudioPane.slides).accessibilityIdentifier("pane-slides")
                }
                .pickerStyle(.segmented)
                .accessibilityIdentifier("studio-pane")
                SettingsButton()
            }
            .padding(.leading, 16).padding(.trailing, 8).padding(.vertical, 4)
            .background(SE.bg) }
        }
        .background(SE.bg)
    }
}
