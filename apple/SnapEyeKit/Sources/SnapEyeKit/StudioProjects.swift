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
            await model.press("project_first_run", arg: ["done": true])
        }
    }

    var welcome: some View {
        ZStack {
            Color.black.opacity(0.55).ignoresSafeArea()
            ScrollView {
                VStack(alignment: .leading, spacing: SE.s2) {
                    HStack(alignment: .top) {
                        Text("Welcome to SnapEye Studio").font(.title2.weight(.semibold)).foregroundStyle(SE.text)
                        Spacer()
                        Button { showHow = true } label: { Image(systemName: "questionmark.circle").font(.title3) }
                            .accessibilityLabel("How Studio works").accessibilityIdentifier("studio-welcome-help")
                    }
                    Text("Start with a ready-made sample project to look around, or begin with a blank studio of your own. You can load the samples later or remove them at any time, and the ? button explains how Studio works.")
                        .font(.subheadline).foregroundStyle(SE.muted)
                    Button("Load the sample project") { chooseFirstRun(samples: true) }
                        .buttonStyle(SEPrimaryButtonStyle()).accessibilityIdentifier("studio-welcome-samples")
                    Button("Start a blank studio") { chooseFirstRun(samples: false) }
                        .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-welcome-blank")
                }
                .padding(SE.s3)
                .frame(maxWidth: 460)
                .background(SE.bg, in: RoundedRectangle(cornerRadius: SE.rLg, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: SE.rLg, style: .continuous).stroke(SE.line))
                .padding(SE.s2)
                .frame(maxWidth: .infinity, minHeight: 0)
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: .infinity, alignment: .center)
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-welcome")
        .sheet(isPresented: $showHow) { howSheet }
    }

    /// "How Studio works": what red and green mean, Take and Cut, cues, record and go live.
    var howSheet: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: SE.s2) {
                    ForEach([("On air and next", "The big picture is on air: it is what viewers, the recording and the stream get. A red outline marks what is on air. A green outline marks the shot picked next; it is not on air yet."),
                             ("Take and Cut", "Take brings the green shot on air with the transition you chose. Cut does it at once, with no transition."),
                             ("Cues", "A cue is one step of your show, such as \"Welcome\" or \"Interview\". It can change the shot, show a title or start a clip. Press Space, or Go in the Rundown, to run the next cue. Red marks the cue you are on, green the next one."),
                             ("Record and Go live", "Record saves the show to a file on this computer. Go live sends it to the streaming service you set up. Stream + Record does both. Choose at the top. Nothing leaves this computer until you press one.")], id: \.0) { entry in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(tr(entry.0)).font(.headline)
                            Text(tr(entry.1)).font(.subheadline).foregroundStyle(SE.muted)
                        }
                    }
                }.padding(SE.s2).frame(maxWidth: .infinity, alignment: .leading)
            }
            .navigationTitle(tr("How Studio works"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showHow = false }.accessibilityIdentifier("studio-how-done") } }
        }
        .accessibilityIdentifier("studio-how")
    }

    /// Save, open, rename, delete, and what opens when Studio starts.
    @ViewBuilder var projectsCard: some View {
        let p = s.projects
        if p.available {
            SECard {
                Text("Projects").font(.headline)
                if let name = p.currentName {
                    Text("This project").font(.caption).foregroundStyle(SE.muted)
                    Text(name).font(.subheadline.weight(.semibold)).accessibilityIdentifier("studio-project-current")
                } else {
                    Text("This studio has not been saved as a project yet.").font(.subheadline).accessibilityIdentifier("studio-project-current")
                }
                Text("Saving keeps the scenes, sources, titles, audio and outputs.").font(.caption).foregroundStyle(SE.muted)
                Button("How Studio works") { showHow = true }.font(.footnote).accessibilityIdentifier("studio-how-open")
                HStack {
                    TextField("Project name", text: $projectName).textFieldStyle(.roundedBorder).accessibilityIdentifier("studio-project-name")
                    Button("Save project") {
                        let name = projectName.trimmingCharacters(in: .whitespaces)
                        Task { await model.press("project_save", arg: name.isEmpty ? [:] : ["name": name]); if model.message == nil { projectName = "" } }
                    }.buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-project-save")
                }
                Text("Saved projects").font(.subheadline.weight(.semibold)).padding(.top, 4)
                if p.list.isEmpty { Text("Nothing saved yet.").font(.caption).foregroundStyle(SE.muted) }
                ForEach(p.list) { sp in
                    HStack {
                        Text(sp.name).lineLimit(1)
                        if sp.id == p.currentID { Image(systemName: "checkmark").foregroundStyle(SE.ok).accessibilityHidden(true) }
                        Spacer()
                        Button("Open") { Task { await model.press("project_open", arg: ["id": sp.id]); if model.message == nil { projectChanged?() } } }
                            .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityIdentifier("studio-project-open-" + sp.id)
// Two buttons, not a pop-up menu (a menu's items cannot be reached by tests or by some assistive tools).
                        Button { renamingProject = sp; renameText = sp.name } label: { Image(systemName: "pencil").font(.title3) }
                            .buttonStyle(.plain).accessibilityLabel("Rename").accessibilityIdentifier("studio-project-rename-" + sp.id)
                        Button { deletingProject = sp } label: { Image(systemName: "trash").font(.title3) }
                            .buttonStyle(.plain).foregroundStyle(SE.rec).accessibilityLabel("Delete").accessibilityIdentifier("studio-project-delete-" + sp.id)
                    }
                    .accessibilityElement(children: .contain).accessibilityIdentifier("studio-project-" + sp.id)
                }
                Button("New blank project") { confirmNewProject = true }
                    .buttonStyle(SESecondaryButtonStyle()).accessibilityIdentifier("studio-project-new")
                Picker("When Studio starts", selection: Binding(get: { p.launch }, set: { v in Task { await model.press("project_launch", arg: ["id": v]) } })) {
                    Text("The one I had open last").tag("last")
                    Text("A blank studio").tag("blank")
                    ForEach(p.list) { Text($0.name).tag($0.id) }
                }
                .accessibilityIdentifier("studio-project-launch")
            }
            .sheet(isPresented: $showHow) { howSheet }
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
        if !s.stripScenes.contains(where: { $0.itemID != sc.itemID }) { Task { await model.showMessage(tr("Add another scene first: the stage can't be left empty.")) }; return }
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
    /// One row per scene with a delete button, in the Scenes panel.
    @ViewBuilder var sceneDeleteCard: some View {
        if s.stripScenes.count > 1 {
            SECard {
                Text("Delete a scene").font(.headline)
                ForEach(s.stripScenes) { sc in
                    HStack {
                        Text(sc.name).lineLimit(1)
                        Spacer()
                        Button { askDelete(scene: sc) } label: { Image(systemName: "trash") }
                            .buttonStyle(SESecondaryButtonStyle()).fixedSize().accessibilityLabel("Delete scene").accessibilityIdentifier("studio-scene-delete-" + sc.itemID)
                    }
                }
            }
        }
    }
}
