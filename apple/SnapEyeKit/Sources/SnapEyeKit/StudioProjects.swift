import SwiftUI

/// What the engine says about saved projects (the `projects` state item; design/STUDIO-PROTOCOL.md).
public struct StudioProjects: Equatable, Sendable {
    public struct Saved: Equatable, Sendable, Identifiable { public var id: String; public var name: String }
    public var available: Bool
    public var list: [Saved]
    public var currentID: String?
    public var currentName: String?
    /// `last`, `blank` or a saved project's id.
    public var launch: String
    public var firstRun: Bool

    public init(available: Bool = false, list: [Saved] = [], currentID: String? = nil, currentName: String? = nil, launch: String = "last", firstRun: Bool = false) {
        self.available = available; self.list = list; self.currentID = currentID; self.currentName = currentName; self.launch = launch; self.firstRun = firstRun
    }
    public init(_ raw: JSONValue?) {
        let r = raw
        available = r?["available"]?.bool ?? false
        list = (r?["list"]?.array ?? []).compactMap { v in
            guard let id = v["id"]?.string else { return nil }
            return Saved(id: id, name: v["name"]?.string ?? id)
        }
        let cur = r?["current"]?.array
        currentID = cur?.first?.string
        currentName = cur.flatMap { $0.count > 1 ? $0[1].string : nil }
        launch = r?["launch"]?.string ?? "last"
        firstRun = r?["first_run"]?.bool ?? false
    }
}

extension StudioState {
    public var projects: StudioProjects { StudioProjects(items("projects").first?.raw) }
}

extension StudioView {
    /// The first thing a new person sees: a sample studio to look around in, or a blank one. Shown only where the host can load the
    /// samples (`loadSamples`) and the engine says the choice has not been made.
    var wantsWelcome: Bool { loadSamples != nil && s.projects.available && s.projects.firstRun }

    func chooseFirstRun(samples: Bool) {
        Task {
            if samples { loadSamples?() }
            // The blank choice says so: the engine leaves no sample in the set-up, whatever an earlier build put there.
            await model.press("project_first_run", arg: samples ? ["done": true] : ["done": true, "samples": false])
        }
    }

    var welcome: some View {
        ZStack {
            StudioTheme.scrim.ignoresSafeArea()
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s2) {
                    HStack(alignment: .top) {
                        Text("Welcome to SnapEye Studio").font(.title2.weight(.semibold)).foregroundStyle(StudioTheme.text)
                        Spacer()
                        Button { showHow = true } label: { Image(systemName: "questionmark.circle") }.buttonStyle(StudioIconButtonStyle())
                            .help("How Studio works").accessibilityLabel("How Studio works").accessibilityIdentifier("studio-welcome-help")
                    }
                    Text("Start with a ready-made sample project to look around, or begin with a blank studio of your own. You can load the samples later or remove them at any time, and the ? button explains how Studio works.")
                        .font(StudioTheme.body).foregroundStyle(StudioTheme.muted)
                    // The one primary of this dialog.
                    Button("Load the sample project") { chooseFirstRun(samples: true) }
                        .buttonStyle(StudioButtonStyle(.primary, height: StudioTheme.barButtonHeight, wide: true)).accessibilityIdentifier("studio-welcome-samples")
                    Button("Start a blank studio") { chooseFirstRun(samples: false) }
                        .buttonStyle(StudioButtonStyle(.secondary, height: StudioTheme.barButtonHeight, wide: true)).accessibilityIdentifier("studio-welcome-blank")
                }
                .padding(StudioTheme.s3)
                .frame(maxWidth: 460)
                .background(StudioTheme.surface, in: RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: StudioTheme.rLg, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
                .padding(StudioTheme.s2)
                .frame(maxWidth: .infinity, minHeight: 0)
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: .infinity, alignment: .center)
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-welcome")
    }

    /// What a key does, in words, for the help sheet (the engine's key map, the `keys` state item).
    func keyLabel(_ press: String) -> String {
        if press.hasPrefix("preview:") { let id = String(press.dropFirst(8)); return s.scenes.first { $0.itemID == id }?.name ?? id }
        switch press {
        case "take": return tr("Take")
        case "cut": return tr("Cut")
        case "go": return tr("Next cue")
        case "back": return tr("Previous cue")
        case "hide_titles": return tr("Hide all")
        case "record": return tr("Record")
        case "bug_enable": return tr("Brand mark")
        case "pause": return tr("Standby")
        case "media_toggle": return tr("Media") + ": " + tr("Play") + " / " + tr("Pause")
        case "media_restart": return tr("Media") + ": " + tr("Restart")
        case "media_stop": return tr("Media") + ": " + tr("Stop")
        default: return press.replacingOccurrences(of: "_", with: " ").replacingOccurrences(of: ":", with: " ").capitalized
        }
    }

    /// "How Studio works": what red and green mean, Take and Cut, cues, Record and Go Live, and the keys.
    var howSheet: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: StudioTheme.s2) {
                    ForEach([("On air and next", "The big picture is on air: it is what viewers, the recording and the stream get. A red outline marks what is on air. A green outline marks the scene picked next; it is not on air yet."),
                             ("Take and Cut", "Take brings the green scene on air with the transition you chose. Cut does it at once, with no transition."),
                             ("Cues", "A cue is one step of your show, such as \"Welcome\" or \"Interview\". It can change the scene, show a title or start a clip. Press Next cue in the Rundown to run the next one. Red marks the cue you are on, green the next one."),
                             ("Record and Go Live", "Record saves the show to a file on this device. Go Live sends it to the destinations you set up. Use both to do both. Nothing leaves this device until you press one.")], id: \.0) { entry in
                        VStack(alignment: .leading, spacing: StudioTheme.s0) {
                            Text(tr(entry.0)).studioCardTitle()
                            Text(tr(entry.1)).font(StudioTheme.body).foregroundStyle(StudioTheme.muted)
                        }
                    }
                    let keys = s.items("keys").first?.raw["bindings"]?.array ?? []
                    if !keys.isEmpty && !StudioTheme.touch {
                        VStack(alignment: .leading, spacing: StudioTheme.s1) {
                            Text("Keyboard shortcuts").studioCardTitle()
                            ForEach(Array(keys.enumerated()), id: \.offset) { _, k in
                                HStack(spacing: StudioTheme.s15) {
                                    Text(k["chord"]?.string ?? "").font(StudioTheme.helper.monospaced()).foregroundStyle(StudioTheme.text)
                                        .padding(.horizontal, StudioTheme.s1).padding(.vertical, 2)
                                        .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous))
                                        .frame(minWidth: 96, alignment: .leading)
                                    Text(keyLabel(k["press"]?.string ?? "")).font(StudioTheme.body).foregroundStyle(StudioTheme.muted)
                                    Spacer(minLength: 0)
                                }
                            }
                        }.accessibilityElement(children: .contain).accessibilityIdentifier("studio-how-keys")
                    }
                }.padding(StudioTheme.s2).frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(StudioTheme.bg)
            .navigationTitle(tr("How Studio works"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showHow = false }.accessibilityIdentifier("studio-how-done") } }
        }
        #if os(macOS)
        .frame(minWidth: 480, minHeight: 520)
        #endif
        .accessibilityIdentifier("studio-how")
    }

    /// Save, open, rename, delete, and what opens when Studio starts.
    @ViewBuilder var projectsCard: some View {
        let p = s.projects
        if p.available {
            StudioCard(tr("Projects")) {
                if let name = p.currentName {
                    Text("This project").studioHelper()
                    Text(name).font(StudioTheme.bodyStrong).accessibilityIdentifier("studio-project-current")
                } else {
                    Text("This studio has not been saved as a project yet.").accessibilityIdentifier("studio-project-current")
                }
                Text("Saving keeps the scenes, sources, titles, audio and outputs.").studioHelper()
                HStack(spacing: StudioTheme.s1) {
                    TextField("Project name", text: $projectName).studioField().accessibilityIdentifier("studio-project-name")
                    Button("Save project") {
                        let name = projectName.trimmingCharacters(in: .whitespaces)
                        Task { await model.press("project_save", arg: name.isEmpty ? [:] : ["name": name]); if model.message == nil { projectName = "" } }
                    }.buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-project-save")
                }
                Text("Saved projects").font(StudioTheme.bodyStrong).padding(.top, StudioTheme.s0)
                if p.list.isEmpty { Text("Nothing saved yet.").studioHelper() }
                ForEach(p.list) { sp in
                    HStack(spacing: StudioTheme.s0) {
                        Text(sp.name).lineLimit(1)
                        if sp.id == p.currentID { Image(systemName: "checkmark").foregroundStyle(StudioTheme.ok).accessibilityHidden(true) }
                        Spacer(minLength: StudioTheme.s1)
                        Button("Open") { Task { await model.press("project_open", arg: ["id": sp.id]); if model.message == nil { projectChanged?() } } }
                            .buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-project-open-" + sp.id)
                        // Two buttons, not a pop-up menu (a menu's items cannot be reached by tests or by some assistive tools).
                        Button { renamingProject = sp; renameText = sp.name } label: { Image(systemName: "pencil") }
                            .buttonStyle(StudioIconButtonStyle()).help("Rename").accessibilityLabel("Rename").accessibilityIdentifier("studio-project-rename-" + sp.id)
                        Button { deletingProject = sp } label: { Image(systemName: "trash") }
                            .buttonStyle(StudioIconButtonStyle(destructive: true)).help("Delete").accessibilityLabel("Delete").accessibilityIdentifier("studio-project-delete-" + sp.id)
                    }
                    .accessibilityElement(children: .contain).accessibilityIdentifier("studio-project-" + sp.id)
                }
                Button("New blank project") { confirmNewProject = true }
                    .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-project-new")
                Text("When Studio starts").studioHelper()
                Picker("When Studio starts", selection: Binding(get: { p.launch }, set: { v in Task { await model.press("project_launch", arg: ["id": v]) } })) {
                    Text("The one I had open last").tag("last")
                    Text("A blank studio").tag("blank")
                    ForEach(p.list) { Text($0.name).tag($0.id) }
                }
                .labelsHidden().accessibilityLabel("When Studio starts").accessibilityIdentifier("studio-project-launch")
            }
            .alert("Rename project", isPresented: Binding(get: { renamingProject != nil }, set: { if !$0 { renamingProject = nil } })) {
                TextField("Project name", text: $renameText)
                Button("Rename") { if let sp = renamingProject { Task { await model.press("project_rename", arg: ["id": sp.id, "name": renameText]) } }; renamingProject = nil }
                Button("Cancel", role: .cancel) { renamingProject = nil }
            }
            .confirmationDialog("Delete this project?", isPresented: Binding(get: { deletingProject != nil }, set: { if !$0 { deletingProject = nil } }), titleVisibility: .visible) {
                Button("Delete", role: .destructive) { if let sp = deletingProject { Task { await model.press("project_delete", arg: ["id": sp.id]) } }; deletingProject = nil }
                Button("Cancel", role: .cancel) { deletingProject = nil }
            } message: { Text("The saved project is removed. What is on screen now is not changed.") }
            .confirmationDialog("Start a blank project?", isPresented: $confirmNewProject, titleVisibility: .visible) {
                Button("New blank project", role: .destructive) { Task { await model.press("project_new"); if model.message == nil { projectChanged?() } } }
                Button("Cancel", role: .cancel) {}
            } message: { Text("The studio on screen is replaced. It is kept as the last session, and saved projects are not touched.") }
        }
    }
}

// MARK: deleting a scene
extension StudioView {
    /// A scene that is on air, or picked next, is replaced first: the stage is never left empty.
    func askDelete(scene sc: StudioItem) {
        if !s.stripScenes.contains(where: { $0.itemID != sc.itemID }) { Task { await model.showMessage(tr("Add another scene first: the stage can't be left empty."), kind: .hint) }; return }
        deletingScene = sc
    }
    func deleteSceneNow(_ sc: StudioItem) {
        Task {
            guard let other = s.stripScenes.first(where: { $0.itemID != sc.itemID }) else { return }
            if sc.program { await model.press("preview:" + other.itemID); await model.press("cut") }
            if sc.program || sc.preview { await model.press("preview:" + other.itemID) }
            await model.press("source_remove", arg: ["id": sc.itemID])
        }
    }
    var sceneDeleteNote: String {
        guard let sc = deletingScene else { return "" }
        return sc.program ? tr("It is on air. Studio puts another scene on air first.") : sc.preview ? tr("It is picked next. Studio picks another scene first.") : ""
    }
}
