import SwiftUI
import SnapEyeKit

struct RootView: View {
    @EnvironmentObject var env: AppEnvironment
    var body: some View {
        TabView(selection: $env.tab) {
            SwiftUI.Tab("Camera", systemImage: "iphone.rear.camera", value: AppTab.camera) { CameraScreen() }
            SwiftUI.Tab("Remote", systemImage: "dot.radiowaves.left.and.right", value: AppTab.remote) { RemoteScreen() }
            SwiftUI.Tab("Capture", systemImage: "record.circle", value: AppTab.capture) { CaptureScreen() }
            SwiftUI.Tab("Present", systemImage: "airplayvideo", value: AppTab.present) { PresentScreen(model: env.presentation) }
            SwiftUI.Tab("Studio", systemImage: "slider.horizontal.3", value: AppTab.studio) { StudioScreen(controller: env.studio) }
        }
        .tabViewStyle(.sidebarAdaptable)
        .background(SE.bg)
        .overlay { ThisScreenOverlay(model: env.presentation) }
    }
}

/// Shared screen frame: title, scroll, readable width on iPad.
struct Screen<Content: View>: View {
    let title: String
    let content: Content
    init(_ title: String, @ViewBuilder _ content: () -> Content) { self.title = title; self.content = content() }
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
        }
    }
}

struct StatusPill: View {
    let text: String
    var tone: Tone = .idle
    enum Tone { case idle, ok, rec }
    var body: some View {
        HStack(spacing: 8) {
            Circle().fill(color).frame(width: 8, height: 8)
            Text(text).font(.subheadline.weight(.semibold)).monospacedDigit()
        }
        .padding(.vertical, 6).padding(.horizontal, 12)
        .background(tone == .idle ? AnyShapeStyle(SE.surface) : AnyShapeStyle(color.opacity(0.14)), in: Capsule())
        .overlay(Capsule().stroke(tone == .idle ? SE.line : .clear))
        .foregroundStyle(tone == .idle ? SE.text : color)
        .accessibilityIdentifier("status")
    }
    var color: Color { tone == .ok ? SE.ok : tone == .rec ? SE.rec : SE.muted }
}
