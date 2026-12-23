import SwiftUI
import AVFoundation
import UIKit
import SnapEyeKit

/// The phone or tablet as a camera for SnapEye on a computer, built as a camera (design/CAMERA-SCREEN.md): the picture fills the
/// window the right way up, one fixed edge holds the round control, the side controls and the word strip of the app's screens,
/// panels float over the picture and nothing scrolls. The camera stays off until the person asks (Scan code, Start camera, Try).
struct CameraScreen: View {
    @EnvironmentObject var env: AppEnvironment
    @ObservedObject var model: CameraModel
    /// The word strip of screens. Off where the sidebar is beside the picture (the iPhone app on a Mac).
    var strip = true
    @State private var interface: CameraUpright.Interface = .portrait
    @FocusState private var fieldFocused: Bool
    /// The on-screen keyboard is up. The controls behind it fade out while the person types (the keyboard would show them through
    /// as a coloured glow); they come back the moment the field lets go.
    @State private var keyboardUp = false
    @AppStorage("camera.fit") private var fit = false
    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// The iPhone app running on a Mac: it is a computer, not a phone.
    private var onMac: Bool { ProcessInfo.processInfo.isiOSAppOnMac }
    private var phone: Bool { UIDevice.current.userInterfaceIdiom == .phone && !onMac }

    var body: some View {
        GeometryReader { g in
            let full = CGSize(width: g.size.width + g.safeAreaInsets.leading + g.safeAreaInsets.trailing,
                              height: g.size.height + g.safeAreaInsets.top + g.safeAreaInsets.bottom)
            let edge = CameraLayout.controlEdge(size: full, phone: phone, interface: interface)
            ZStack {
                // One element, "Camera picture", the size of the window. Its id says what it is: `camera-preview` (the
                // viewfinder at rest, or a real camera), `try-camera-picture` (Try), `demo-picture` (the drawn stand-in).
                // One id on one element: nested accessibility containers can fold into each other and lose one.
                picture(landscape: full.width > full.height)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .ignoresSafeArea()
                scrims(edge)
                controls(edge)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: edge)
            }
            .frame(width: g.size.width, height: g.size.height)
        }
        .background(StudioTheme.picture.ignoresSafeArea())
        .background(InterfaceProbe { interface = $0 })
        .ignoresSafeArea(.keyboard)
        .studioDark()
        .foregroundStyle(StudioTheme.text)
        .persistentSystemOverlays(model.mode == .start ? .automatic : .hidden)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("camera-root")
        .accessibilityAction(.escape) {
            if model.mode == .scanning { model.cancelScan() } else if model.mode == .trying { model.stopTrying() }
        }
        .onAppear { model.screen(visible: true); model.scene(active: phase == .active) }
        .onDisappear { model.screen(visible: false) }
        .onChange(of: phase) { _, p in model.scene(active: p == .active) }
        .onChange(of: model.mode) { _, _ in model.updateIdleTimer() }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { n in
            keyboardUp = ((n.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect)?.height ?? 0) > 150
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in keyboardUp = false }
    }

    /// Typing with the keyboard up: the control edge steps aside (it is under the keyboard, or beside it, and not what the person is using).
    private var typing: Bool { fieldFocused && keyboardUp }

    // MARK: The picture

    @ViewBuilder func picture(landscape: Bool) -> some View {
        switch model.mode {
        case .start:
            Viewfinder.Rest().pictureElement("camera-preview")
        case .scanning:
            if model.pretend { standIn(fitTo: nil).pictureElement("demo-picture") }
            else {
                QRScanner(front: model.scanFront, onCode: { model.scanned($0) },
                          onUnavailable: { model.scannerUnavailable(denied: $0) })
                    .pictureElement("camera-preview")
            }
        case .trying:
            Group {
                if model.local.available && !model.local.denied {
                    Viewfinder(session: model.local.session, device: model.local.device, fit: fit).pictureElement("try-camera-picture")
                } else {
                    standIn(fitTo: fit ? landscape : nil).pictureElement("try-camera-picture")
                }
            }
            .task { await model.local.start() }
            .onDisappear { model.local.stop() }
        case .session:
            if model.real {
                if let c = model.capture { Viewfinder(session: c.session, device: c.device, fit: fit).pictureElement("camera-preview") }
                else { Viewfinder.Rest().pictureElement("camera-preview") }
            } else {
                standIn(fitTo: fit ? landscape : nil).pictureElement("demo-picture")
            }
        }
    }

    /// The drawn stand-in, full window, or fitted at the shape the computer gets (16:9, or 9:16 held upright).
    @ViewBuilder func standIn(fitTo landscape: Bool?) -> some View {
        if let landscape {
            DemoPicture().aspectRatio(landscape ? 16 / 9 : 9 / 16, contentMode: .fit)
                .frame(maxWidth: .infinity, maxHeight: .infinity).background(StudioTheme.picture)
        } else { DemoPicture() }
    }

    /// Black gradients under the top row and the control edge, so captions read on any picture. Decorative.
    @ViewBuilder func scrims(_ edge: CameraLayout.Edge) -> some View {
        // Eased, so no edge of the shade can be seen on a bright picture: the shade grows slowly, then settles.
        let fadeIn: [Gradient.Stop] = [.init(color: .clear, location: 0), .init(color: .black.opacity(0.12), location: 0.35),
                                       .init(color: .black.opacity(0.35), location: 0.7), .init(color: .black.opacity(0.55), location: 1)]
        let fadeOut: [Gradient.Stop] = [.init(color: .black.opacity(0.55), location: 0), .init(color: .black.opacity(0.35), location: 0.3),
                                        .init(color: .black.opacity(0.12), location: 0.65), .init(color: .clear, location: 1)]
        ZStack {
            VStack { LinearGradient(stops: fadeOut, startPoint: .top, endPoint: .bottom).frame(height: 110); Spacer(minLength: 0) }
            switch edge {
            case .bottom: VStack { Spacer(minLength: 0); LinearGradient(stops: fadeIn, startPoint: .top, endPoint: .bottom).frame(height: 200) }
            case .right: HStack { Spacer(minLength: 0); LinearGradient(stops: fadeIn, startPoint: .leading, endPoint: .trailing).frame(width: 280) }
            case .left: HStack { LinearGradient(stops: fadeOut, startPoint: .leading, endPoint: .trailing).frame(width: 280); Spacer(minLength: 0) }
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    // MARK: Controls

    @ViewBuilder func controls(_ edge: CameraLayout.Edge) -> some View {
        Group {
            switch edge {
            case .bottom:
                VStack(spacing: 0) {
                    topRow(aboutLeading: false)
                    freeArea
                    controlRow.frame(height: 100).edgeAside(typing)
                    if strip { ModeStrip(selection: $env.tab, vertical: false).frame(height: 44).edgeAside(typing) }
                }
            case .right:
                HStack(spacing: StudioTheme.s1) {
                    VStack(spacing: 0) { topRow(aboutLeading: true); freeArea }
                    controlColumn.edgeAside(typing)
                    if strip { ModeStrip(selection: $env.tab, vertical: true).edgeAside(typing) }
                }
            case .left:
                HStack(spacing: StudioTheme.s1) {
                    if strip { ModeStrip(selection: $env.tab, vertical: true).edgeAside(typing) }
                    controlColumn.edgeAside(typing)
                    VStack(spacing: 0) { topRow(aboutLeading: false); freeArea }
                }
            }
        }
        .padding(StudioTheme.s1)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("camera-safe-area")
    }

    func topRow(aboutLeading: Bool) -> some View {
        ZStack {
            if model.mode == .session, model.state == .connected {
                // The streaming clock: the pill is drawn again each second.
                TimelineView(.periodic(from: .now, by: 1)) { _ in
                    CameraPill(text: streamingText, tone: .live, id: "status").padding(.horizontal, 52)
                }
            } else if let p = pill { CameraPill(text: p.text, tone: p.tone, id: p.id).padding(.horizontal, 52) }
            HStack {
                if !aboutLeading { Spacer(minLength: 0) }
                SettingsButton(glass: true)
                if aboutLeading { Spacer(minLength: 0) }
            }
        }
        .frame(height: 44)
        .padding(.bottom, StudioTheme.s1)
    }

    var pill: (text: String, tone: CameraPill.Tone, id: String)? {
        switch model.mode {
        case .start: return nil
        case .scanning: return (tr("Scan SnapEye's code"), .accent, "status")
        case .trying: return (tr("Sample: not sent anywhere"), .info, "try-camera-badge")
        case .session:
            switch model.state {
            case .connected?: return (streamingText, .live, "status")
            case .reconnecting?: return (tr("Reconnecting…"), .muted, "status")
            default: return model.answerCode == nil ? (tr("Starting…"), .muted, "status") : (tr("Waiting for the computer"), .info, "status")
            }
        }
    }

    var streamingText: String {
        guard let since = model.streamingSince else { return tr("Streaming") }
        let s = max(0, Int(Date().timeIntervalSince(since)))
        let clock = s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
        return trf("Streaming %@", clock)
    }

    /// The window less the safe area, the top row and the control edge: panels and notes live here and can never cover a control.
    var freeArea: some View {
        GeometryReader { g in
            ZStack(alignment: .top) {
                Color.clear
                if model.mode == .scanning {
                    RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous)
                        .strokeBorder(StudioTheme.accent, lineWidth: 3)
                        .frame(width: min(240, g.size.width * 0.8, g.size.height * 0.8), height: min(240, g.size.width * 0.8, g.size.height * 0.8))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .accessibilityHidden(true)
                }
                panel(in: g.size)
                if let note = note {
                    VStack { Spacer(minLength: 0); HintChip(text: note) }
                        .frame(maxWidth: .infinity)
                        .padding(.bottom, StudioTheme.s15)   // a line of air between the note and the round control
                }
            }
        }
    }

    var note: String? {
        if let h = model.hint { return h }
        guard model.mode == .trying else { return nil }
        if model.local.denied { return tr("Allow the camera in Settings to see yourself here.") }
        if !model.local.available { return tr("This device has no camera, so a sample picture is shown.") }
        return tr("Pair a computer and it receives this picture and your sound, and can put it on the program.")
    }

    @ViewBuilder func panel(in size: CGSize) -> some View {
        switch model.mode {
        case .start: startPanel(in: size)
        case .session:
            if let code = model.answerCode, model.state == .connecting {
                AnswerPanel(code: code, copied: $model.copied, size: size)
                    .transition(reduceMotion ? .identity : .opacity)
            }
        case .scanning, .trying: EmptyView()
        }
    }

    // MARK: First screen

    func startPanel(in size: CGSize) -> some View {
        // Long translations on a short window: the title goes first, then the helper; the field, its button and Try never do.
        let roomy = size.height >= 250
        let tight = size.height < 200
        // With the keyboard up on a short window (a phone on its side) the field must stay above it, so the title, the helper and Try
        // step aside; anywhere with room (an iPad, a phone upright) nothing is hidden, the privacy line and Try included.
        let showAll = !fieldFocused || size.height >= 330
        return CameraPanel {
            if showAll && model.refused == nil {
                if roomy {
                    Text(onMac ? LocalizedStringKey("Use this Mac as a camera")
                         : UIDevice.current.userInterfaceIdiom == .pad ? LocalizedStringKey("Use this iPad as a camera") : LocalizedStringKey("Use this phone as a camera"))
                        .font(StudioTheme.panelTitle).foregroundStyle(StudioTheme.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !tight {
                    Text(onMac ? LocalizedStringKey("Scan the code SnapEye shows on the other computer, or paste its link. The picture and sound go only to that computer, which may record or stream them.")
                               : LocalizedStringKey("Scan the code SnapEye shows on your computer, or paste its link. The picture and sound go only to that computer, which may record or stream them."))
                        .studioHelper().fixedSize(horizontal: false, vertical: true)
                }
            }
            if let refused = model.refused {
                Text(refused == .scan ? LocalizedStringKey("Allow the camera in Settings to scan a code, or paste the link instead.")
                                      : LocalizedStringKey("SnapEye cannot use the camera. Allow the camera in Settings to send a picture."))
                    .font(StudioTheme.body).foregroundStyle(StudioTheme.text).fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("camera-refused")
                Button("Open Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                }
                .buttonStyle(StudioButtonStyle(.primary, wide: true)).accessibilityIdentifier("camera-open-settings")
            }
            HStack(spacing: StudioTheme.s1) {
                TextField("Paste the link or code", text: $model.input)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .submitLabel(.go).onSubmit(startFromField)
                    .focused($fieldFocused)
                    .studioField().frame(height: StudioTheme.buttonHeight)
                    .accessibilityIdentifier("camera-input")
                Button("Start camera", action: startFromField)
                    .buttonStyle(StudioButtonStyle(.secondary))
                    .fixedSize()
                    .disabled(model.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("start-camera")
            }
            if let e = model.error {
                Text(e).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("camera-error")
            }
            if showAll {
                Button { fieldFocused = false; model.startTrying() } label: {
                    Label("Try without a computer", systemImage: "play.rectangle")
                }
                .buttonStyle(StudioButtonStyle(.quiet, wide: true))
                .accessibilityIdentifier("try-camera")
            }
        }
        .padding(.top, StudioTheme.s1)
        .frame(maxWidth: .infinity)
    }

    func startFromField() {
        fieldFocused = false
        model.begin(model.input)
    }

    // MARK: The control edge

    /// The round control for the state.
    var round: some View {
        Group {
            switch model.mode {
            case .start: RoundControl(kind: .scan, caption: "Scan code", id: "scan-camera") { fieldFocused = false; model.scan() }
            case .scanning: RoundControl(kind: .cancel, caption: "Cancel", id: "scan-cancel") { model.cancelScan() }
            case .trying: RoundControl(kind: .back, caption: "Back to pairing", id: "try-camera-back") { model.stopTrying() }
            case .session:
                RoundControl(kind: .stop, caption: "Stop", id: "stop-camera",
                             busy: model.state == .connecting && model.answerCode == nil && !model.pretend) { model.stop() }
            }
        }
    }

    static let tryFlipID = "try-camera-flip"
    var canFlip: Bool { model.pretend || model.local.canFlip }
    var namedCameras: [AVCaptureDevice] { model.real ? WebRTCCameraLink.namedCameras() : [] }

    @ViewBuilder var flipControl: some View {
        if onMac {
            if model.mode == .session, namedCameras.count > 1 {
                Menu {
                    ForEach(namedCameras, id: \.uniqueID) { d in
                        Button(d.localizedName) { Task { await model.useCamera(id: d.uniqueID) } }
                    }
                } label: { SideFace(glyph: "web.camera", caption: "Camera") }
                .accessibilityLabel("Choose camera").accessibilityIdentifier("camera-choice")
            }
        } else if model.mode != .start, model.mode != .scanning, CameraLenses.offersChoice(model.lenses) {
            // More than front and back: a menu of the lenses, in place of Flip (one control, never both). It floats like every side control.
            Menu {
                ForEach(model.lenses) { l in
                    Button { Task { await model.chooseLens(l) } } label: {
                        if l.id == model.currentLensID { Label(l.name, systemImage: "checkmark") } else { Text(l.name) }
                    }
                }
            } label: { SideFace(glyph: "camera.rotate", caption: "Lens") }
            .accessibilityLabel("Choose lens").accessibilityIdentifier(model.mode == .trying ? Self.tryFlipID : "flip")
        } else if model.mode != .start, canFlip {
            SideControl(glyph: "camera.rotate", caption: "Flip", label: "Flip camera",
                        id: model.mode == .trying ? "try-camera-flip" : "flip") { Task { await model.flip() } }
        }
    }
    @ViewBuilder var fitControl: some View {
        if model.mode == .trying || model.mode == .session {
            SideControl(glyph: fit ? "arrow.up.left.and.arrow.down.right" : "arrow.down.right.and.arrow.up.left",
                        caption: fit ? "Fill" : "Fit", label: fit ? "Fill the screen" : "Show the whole picture", id: "camera-fit") { fit.toggle() }
        }
    }
    @ViewBuilder var micControl: some View {
        if model.mode == .session {
            MicrophoneControl(isOn: Binding(get: { model.session?.microphone ?? true }, set: { model.setMicrophone($0) }))
        }
    }
    @ViewBuilder var dimControl: some View {
        if model.mode == .session, !onMac {
            SideControl(glyph: "moon", caption: "Dim", label: "Dim screen while streaming", id: "camera-dim") { model.dim = true }
        }
    }

    /// A slot keeps its place when its control is absent, so nothing moves between states.
    func slot<V: View>(_ v: V, round: Bool = false, height: CGFloat = 62) -> some View {
        ZStack { v }.frame(width: round ? RoundControl.width : SideControl.width, height: round ? 100 : height)
    }

    /// Bottom edge, leading to trailing. Streaming: Dim, Microphone, round control, Fit, Flip. Try and scan have fewer controls, so
    /// they sit either side of the round control (Fit, round control, Flip) and the row stays balanced.
    var controlRow: some View {
        HStack(spacing: 6) {
            if model.mode == .session {
                slot(dimControl); slot(micControl); slot(round, round: true); slot(fitControl); slot(flipControl)
            } else {
                slot(EmptyView()); slot(fitControl); slot(round, round: true); slot(flipControl); slot(EmptyView())
            }
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("camera-controls")
    }

    /// A side edge, top to bottom: Flip, Fit, round control, Microphone, Dim (streaming); in try and scan, Flip and Fit either side
    /// of the round control.
    var controlColumn: some View {
        // 4 x 60 + 96 + 4 x 2 = 344 pt: the five places fit a 375 pt window (the smallest phone on its side) with its edge padding.
        VStack(spacing: 2) {
            if model.mode == .session {
                slot(flipControl, height: 60); slot(fitControl, height: 60); slot(round, round: true).frame(height: 96); slot(micControl, height: 60); slot(dimControl, height: 60)
            } else {
                slot(EmptyView(), height: 60); slot(flipControl, height: 60); slot(round, round: true).frame(height: 96); slot(fitControl, height: 60); slot(EmptyView(), height: 60)
            }
        }
        .frame(width: RoundControl.width)
        .frame(maxHeight: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("camera-controls")
    }
}

private extension View {
    /// Out of sight, out of reach and out of VoiceOver's way while the person types.
    func edgeAside(_ aside: Bool) -> some View {
        opacity(aside ? 0 : 1).allowsHitTesting(!aside).accessibilityHidden(aside)
            .animation(.easeInOut(duration: 0.15), value: aside)
    }

    /// The picture as one accessibility element the size of the window.
    func pictureElement(_ id: String) -> some View {
        frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Camera picture")
            .accessibilityAddTraits(.isImage)
            .accessibilityIdentifier(id)
            .accessibilitySortPriority(10)
    }
}

extension Viewfinder {
    /// The viewfinder at rest, before the camera is asked for: dark, with a faint thirds grid.
    struct Rest: View {
        var body: some View {
            GeometryReader { g in
                Path { p in
                    for i in 1...2 {
                        let x = g.size.width * CGFloat(i) / 3, y = g.size.height * CGFloat(i) / 3
                        p.move(to: CGPoint(x: x, y: 0)); p.addLine(to: CGPoint(x: x, y: g.size.height))
                        p.move(to: CGPoint(x: 0, y: y)); p.addLine(to: CGPoint(x: g.size.width, y: y))
                    }
                }
                .stroke(StudioTheme.glassLine, lineWidth: 1)
            }
            .background(StudioTheme.picture)
        }
    }
}

/// The code to send back to the computer: QR, the code in one line, Copy and Share. Leaves when the computer connects.
private struct AnswerPanel: View {
    let code: String
    @Binding var copied: Bool
    let size: CGSize

    var body: some View {
        let side = size.width > size.height && size.width >= 400
        let qr = side ? min(150, size.height - 72) : max(110, min(180, size.height - 260))
        CameraPanel(maxWidth: side ? 560 : 420) {
            if side {
                HStack(alignment: .top, spacing: StudioTheme.s15) {
                    qrImage(qr)
                    VStack(alignment: .leading, spacing: StudioTheme.s15) { words; buttons }
                }
            } else {
                words
                qrImage(qr).frame(maxWidth: .infinity)
                buttons
            }
        }
        .padding(.top, StudioTheme.s1)
        .frame(maxWidth: .infinity)
    }

    var words: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("Send this code back to your computer").font(StudioTheme.panelTitle).foregroundStyle(StudioTheme.text)
                .fixedSize(horizontal: false, vertical: true)
            Text("In SnapEye, paste it into the answer box, or let the computer scan this QR code.").studioHelper()
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder func qrImage(_ side: CGFloat) -> some View {
        if let img = QRImage.make(code) {
            Image(uiImage: img).interpolation(.none).resizable().scaledToFit()
                .padding(8).background(Color.white, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                .frame(width: side, height: side)
                .accessibilityElement().accessibilityLabel("QR code of your answer").accessibilityAddTraits(.isImage)
                .accessibilityIdentifier("answer-qr")
        }
    }

    var buttons: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text(code).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle).foregroundStyle(StudioTheme.muted)
                .accessibilityIdentifier("answer-code")
            HStack(spacing: StudioTheme.s1) {
                Button { UIPasteboard.general.string = code; copied = true } label: {
                    Label(copied ? tr("Copied") : tr("Copy"), systemImage: copied ? "checkmark" : "doc.on.doc")
                }
                .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("copy-code")
                ShareLink(item: code) { Label("Share", systemImage: "square.and.arrow.up") }
                    .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("share-code")
            }
        }
    }
}
