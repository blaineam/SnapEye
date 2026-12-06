import SwiftUI
import AppKit
import SnapEyeKit
import SnapEyeMacCore

/// `SnapEye --store-art <folder>` draws the three store pictures at 2880 x 1800 from demo data only and exits.
/// Nothing is captured, no setting or file of the owner's is read or written; run it under a throwaway bundle id.
/// The pictures are the real views (the area picker's own drawing, the Studio window, the recorder's overlay maths)
/// over a drawn desktop, because a hosted runner cannot grant Screen Recording.
@MainActor
enum StoreArt {
    static let size = CGSize(width: 1440, height: 900)   // x2 = 2880 x 1800

    static func run(into dir: URL) async {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let shots: [(String, NSImage?)] = [
            ("mac-1-quick-capture", render(AnyView(quickCapture))),
            ("mac-2-recording-camera", render(AnyView(recording))),
            ("mac-3-studio", await studio()),
        ]
        for (name, img) in shots {
            guard let img, let tiff = img.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
                  let png = rep.representation(using: .png, properties: [:]) else { print("store-art: \(name) failed"); continue }
            try? png.write(to: dir.appendingPathComponent("\(name).png"))
            print("store-art: \(name) \(rep.pixelsWide)x\(rep.pixelsHigh)")
        }
    }

    // MARK: pictures

    /// A desktop: soft wallpaper, a menu bar and a demo document window.
    static func desktop(recording: Bool, content: some View = EmptyView()) -> some View {
        ZStack(alignment: .top) {
            LinearGradient(colors: [Color(red: 0.10, green: 0.24, blue: 0.38), Color(red: 0.16, green: 0.42, blue: 0.52), Color(red: 0.30, green: 0.30, blue: 0.55)], startPoint: .topLeading, endPoint: .bottomTrailing)
            demoWindow.padding(.top, 90).padding(.horizontal, 150).padding(.bottom, 90)
            content
            menuBar(recording: recording)
        }
        .frame(width: size.width, height: size.height)
    }

    static var demoWindow: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Circle().fill(.red.opacity(0.8)).frame(width: 12)
                Circle().fill(Color.gray.opacity(0.5)).frame(width: 12); Circle().fill(.green.opacity(0.8)).frame(width: 12)
                Spacer(); Text("Launch plan").font(.system(size: 13, weight: .medium)).foregroundColor(.black.opacity(0.6)); Spacer()
            }.padding(.horizontal, 14).frame(height: 40).background(Color(white: 0.94))
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(["Overview", "Schedule", "Budget", "Team", "Notes"], id: \.self) { Text(LocalizedStringKey($0)).font(.system(size: 15)).foregroundColor(.black.opacity(0.65)) }
                    Spacer()
                }.padding(20).frame(width: 200, alignment: .leading).background(Color(white: 0.97))
                VStack(alignment: .leading, spacing: 18) {
                    Text("Spring launch").font(.system(size: 34, weight: .bold)).foregroundColor(.black.opacity(0.85))
                    Text("Everything the team needs for the first week, in one place.").font(.system(size: 17)).foregroundColor(.black.opacity(0.55))
                    HStack(spacing: 18) {
                        ForEach([("Posts", "24"), ("Videos", "6"), ("Emails", "3")], id: \.0) { k, v in
                            VStack(alignment: .leading, spacing: 4) { Text(v).font(.system(size: 38, weight: .bold)); Text(LocalizedStringKey(k)).font(.system(size: 14)).foregroundColor(.black.opacity(0.5)) }
                                .foregroundColor(.black.opacity(0.85)).padding(18).frame(maxWidth: .infinity, alignment: .leading)
                                .background(RoundedRectangle(cornerRadius: 14).fill(Color(red: 0.88, green: 0.94, blue: 0.97)))
                        }
                    }
                    ForEach(0..<4, id: \.self) { i in
                        HStack { Circle().fill(Color(red: 0.16, green: 0.5, blue: 0.6)).frame(width: 10); Text(LocalizedStringKey(["Finish the intro video", "Review captions", "Send the newsletter", "Post the announcement"][i])).font(.system(size: 16)).foregroundColor(.black.opacity(0.7)); Spacer() }
                    }
                    Spacer()
                }.padding(32).frame(maxWidth: .infinity, alignment: .leading)
            }.background(Color.white)
        }
        .clipShape(RoundedRectangle(cornerRadius: 14)).shadow(color: .black.opacity(0.35), radius: 30, y: 14)
    }

    static func menuBar(recording: Bool) -> some View {
        HStack(spacing: 18) {
            Image(systemName: "applelogo"); Text("SnapEye").fontWeight(.bold)
            Text("File"); Text("Edit"); Text("View"); Text("Window")
            Spacer()
            if recording {
                HStack(spacing: 6) { Circle().fill(Color(red: 0.89, green: 0.16, blue: 0.25)).frame(width: 9); Text("00:42").monospacedDigit() }
            }
            Image(nsImage: MenuBarIcon.image(recording: recording)).renderingMode(.template)
            Image(systemName: "wifi"); Image(systemName: "battery.100"); Text("Tue 9:41 AM")
        }
        .font(.system(size: 14)).foregroundColor(.white).padding(.horizontal, 16).frame(height: 30).frame(maxWidth: .infinity)
        .background(.black.opacity(0.35))
    }

    /// The area picker's real drawing (veil, selection, size readout) over the desktop.
    static var quickCapture: some View {
        desktop(recording: false, content: RegionDemo())
    }

    struct RegionDemo: NSViewRepresentable {
        func makeNSView(context: Context) -> NSView {
            let v = RegionPicker.DragView(frame: NSRect(origin: .zero, size: StoreArt.size)); v.scale = 2
            v.start = NSPoint(x: 300, y: 200); v.current = NSPoint(x: 1120, y: 660)
            return v
        }
        func updateNSView(_ v: NSView, context: Context) {}
    }

    /// A recording in progress: the screen with the camera overlay placed by the recorder's own rule, and the red badge.
    static var recording: some View {
        let cam = StudioDemoTransport.testPicture(1, size: CGSize(width: 640, height: 360))
        let r = Compositor.overlayRect(frame: (Int(size.width), Int(size.height)), camera: (16, 9), corner: .bottomRight, fraction: 0.22)
        return desktop(recording: true, content: ZStack(alignment: .topLeading) {
            Color.clear
            if let cam {
                Image(decorative: cam, scale: 1).resizable().scaledToFill()
                    .frame(width: r.width, height: r.height).clipShape(RoundedRectangle(cornerRadius: 18))
                    .overlay(RoundedRectangle(cornerRadius: 18).stroke(.white.opacity(0.8), lineWidth: 3))
                    .shadow(color: .black.opacity(0.4), radius: 14, y: 6)
                    .offset(x: r.minX, y: size.height - r.maxY)   // Core Image origin is bottom-left
            }
        })
    }

    static func studio() async -> NSImage? {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        var thumbs: [String: CGImage] = [:]
        for (i, id) in ["wide", "cam1", "closeup", "guest", "slides"].enumerated() { thumbs[id] = StudioDemoTransport.testPicture(i, size: CGSize(width: 320, height: 180)) }
        let pictures = StudioPictures(program: StudioDemoTransport.testPicture(0, size: CGSize(width: 1920, height: 1080)),
                                      preview: StudioDemoTransport.testPicture(1), thumbs: thumbs)
        let view = StudioView(model: model, pictures: pictures, cameras: [StudioCamera(id: "c", name: "Built-in camera", on: true)],
                              mediaImport: AnyView(Text("Add video…")), chooseLogo: { nil }, layout: .wide, initialPanel: nil)
        return render(AnyView(view.frame(width: size.width, height: size.height)))
    }

    // MARK: rendering

    static func render(_ view: AnyView) -> NSImage? {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height).environment(\.colorScheme, .light))
        hosting.frame = NSRect(origin: .zero, size: size)
        let win = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        win.appearance = NSAppearance(named: .aqua)
        win.contentView = hosting
        win.displayIfNeeded(); hosting.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else { return nil }
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        let image = NSImage(size: size); image.addRepresentation(rep)
        return image
    }
}
