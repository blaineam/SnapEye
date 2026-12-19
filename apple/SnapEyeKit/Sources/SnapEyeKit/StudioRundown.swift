import SwiftUI
import UniformTypeIdentifiers

// The Rundown panel's body (design/STUDIO-RUNDOWN.md): a rundown that explains itself. The show is planned as steps; during
// the show one button, Next, puts the next step on air. A person sees the word "step" everywhere; "cue" is the protocol's
// word and stays in ids. The logic is in StudioRundownLogic.swift; StudioView keeps `cues` and `followSpeech` as call sites.

/// The rundown card: the explanation and the first step when it is empty; the run bar and the steps when it is not.
struct RundownCard: View {
    @ObservedObject var model: StudioModel
    /// The strip's pictures by scene id, for the rows and the editor's scene tiles.
    var thumbs: [String: CGImage]
    /// A phone's panel (a sheet): one column, the Next button on its own row, a short list while running.
    var compact: Bool
    /// Preview first is on: the stage has its own green "Next", so the helper says the step does not wait for Take.
    var previewFirst: Bool
    @Environment(\.studioRemote) private var remote
    @State private var editing: Bool
    @State private var openStep: String?
    @State private var choosingExample: Bool
    @State private var showAll = false
    @State private var removing: RundownStep?
    @State private var dragging: String?

    init(model: StudioModel, thumbs: [String: CGImage] = [:], compact: Bool, previewFirst: Bool = false, editing: Bool = false, openStep: String? = nil, choosingExample: Bool = false) {
        self.model = model; self.thumbs = thumbs; self.compact = compact; self.previewFirst = previewFirst
        _editing = State(initialValue: editing); _openStep = State(initialValue: openStep); _choosingExample = State(initialValue: choosingExample)
    }

    /// For pictures of the panel (the gallery, store art): a step id set here before the panel is made opens it in edit mode
    /// with that step's editor open. Nil everywhere else.
    @MainActor static var opensEditing: String?

    private var s: StudioState { model.state }
    private var steps: [RundownStep] { s.steps }
    private var run: RundownRunState { s.rundownRun }

    var body: some View {
        StudioCard {
            if steps.isEmpty { empty } else { bar; list; if editing { adders } }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-rundown")
        // A rundown that became empty (the last step removed, an example undone) is the empty panel again, not edit mode.
        .onChange(of: steps.isEmpty) { _, none in if none { editing = false; openStep = nil } }
    }

    // MARK: empty

    /// Why a rundown, then the one thing to do. Nothing here is disabled and nothing is a run control: there is nothing to run.
    @ViewBuilder private var empty: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: StudioTheme.s0) {
                Text("Plan your show as steps.").font(StudioTheme.bodyStrong).foregroundStyle(StudioTheme.text)
                Text("Each step sets the scene, titles and clips at once. During the show you press one button: Next.")
                    .studioHelper().fixedSize(horizontal: false, vertical: true)
            }
            .accessibilityElement(children: .combine).accessibilityIdentifier("studio-rundown-empty")
            Button { Task { await addFromAir() } } label: { Label("Add the first step", systemImage: "plus") }
                .buttonStyle(StudioButtonStyle(.primary, wide: compact)).padding(.top, StudioTheme.s15)
                .accessibilityIdentifier("studio-rundown-add-first")
            Text("Saves what is on air now as step 1.").studioHelper().padding(.top, StudioTheme.s0)
            if choosingExample { examples.padding(.top, StudioTheme.s1) } else {
                Button { choosingExample = true } label: {
                    HStack(spacing: StudioTheme.s0) { Text("Start from an example"); Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(StudioTheme.muted) }
                }
                    .buttonStyle(StudioButtonStyle(.quiet)).padding(.leading, -StudioTheme.s1)
                    .accessibilityIdentifier("studio-rundown-examples")
                Text(RundownExample.exampleLine(hasClips: !s.clips.isEmpty)).studioHelper().fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("studio-rundown-example")
            }
        }
    }

    /// The three examples, in place: plain buttons, so every test and assistive tool reaches them.
    private var examples: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("Start from an example").font(StudioTheme.helperStrong).foregroundStyle(StudioTheme.text)
            StudioFlow(spacing: StudioTheme.s1) {
                ForEach(RundownExample.allCases) { e in
                    Button(e.title) { Task { await addExample(e) } }.buttonStyle(StudioButtonStyle(.secondary))
                        .accessibilityIdentifier("studio-rundown-example-" + e.slug)
                }
            }
            Text("The steps start empty. Open each one and choose what it shows.").studioHelper().fixedSize(horizontal: false, vertical: true)
        }
    }

    // MARK: the run bar

    private var nextStep: RundownStep? { steps.first(where: \.next) }
    private var undoOffered: Bool { editing && s.control("rundown_undo")?.disabled == false }

    /// Previous, Next and Edit. Next is the panel's one primary and names the step it puts on air; at the end there is no
    /// primary at all. A control that could do nothing is not drawn.
    @ViewBuilder private var bar: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            if compact { twoRows } else { ViewThatFits(in: .horizontal) { oneRow; twoRows } }
            helpLine
        }
    }

    private var oneRow: some View {
        HStack(spacing: StudioTheme.s1) { previousButton(named: true); nextButton(wide: false); Spacer(minLength: 0); undoButton; editButton }
    }
    private var twoRows: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            HStack(spacing: StudioTheme.s1) { previousButton(named: !compact); Spacer(minLength: 0); undoButton; editButton }
            nextButton(wide: true)
        }
    }

    @ViewBuilder private func previousButton(named: Bool) -> some View {
        if let p = RundownRun.previous(steps) {
            Button { Task { await model.press("back") } } label: { Label(named ? trf("Previous: %@", p.name) : tr("Previous"), systemImage: "chevron.left") }
                .buttonStyle(StudioButtonStyle(.quiet)).padding(.leading, -StudioTheme.s1)
                .help("Puts the step before on air again").accessibilityLabel(trf("Previous: %@", p.name))
                .accessibilityIdentifier("studio-cue-back")
        }
    }

    @ViewBuilder private func nextButton(wide: Bool) -> some View {
        if let n = nextStep {
            Button { Task { await model.press("go") } } label: { Label(trf("Next: %@", n.name), systemImage: "play.fill").truncationMode(.middle) }
                // A step that does nothing yet is not THE action: the quiet style, and the blue line under it says how to fill it.
                .buttonStyle(StudioButtonStyle(n.actions.isEmpty ? .secondary : .primary, wide: wide))
                .accessibilityLabel(trf("Next: %@", n.name)).accessibilityIdentifier("studio-cue-go")
        } else {
            // Side by side where both fit whole; one under the other where they do not (a narrow panel, a long language).
            ViewThatFits(in: .horizontal) {
                HStack(spacing: StudioTheme.s1) { endWords; Spacer(minLength: 0); restartButton }
                VStack(alignment: .leading, spacing: StudioTheme.s1) { endWords; restartButton }
            }
            .frame(minHeight: StudioTheme.buttonHeight)
        }
    }
    private var endWords: some View {
        Text("End of the rundown").font(StudioTheme.bodyStrong).foregroundStyle(StudioTheme.text).fixedSize().accessibilityIdentifier("studio-rundown-end")
    }
    /// Makes step 1 next and changes nothing on air; only an engine that can choose the next step is asked.
    @ViewBuilder private var restartButton: some View {
        if run.canArm {
            Button("Back to the start") { Task { await model.press("cue_arm", arg: ["index": 0]) } }
                .buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-rundown-restart")
        }
    }

    @ViewBuilder private var undoButton: some View {
        if undoOffered {
            Button("Undo") { Task { await model.press("rundown_undo") } }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-rundown-undo")
        }
    }
    private var editButton: some View {
        Button(tr(editing ? "Finish editing" : "Edit")) { editing.toggle(); if !editing { openStep = nil } }
            .buttonStyle(StudioButtonStyle(.quiet, selected: editing)).accessibilityIdentifier("studio-cues-edit")
    }

    /// What Next will do, in a line: it puts the step on air (and does not wait for Take); or it is empty; or it goes by itself.
    @ViewBuilder private var helpLine: some View {
        switch RundownRun.help(next: nextStep, nextInUs: run.nextInUs, previewFirst: previewFirst) {
        case .plain: Text("Next puts the step on air.").studioHelper().accessibilityIdentifier("studio-rundown-takes")
        case .noWait: Text("Next puts the step on air. It does not wait for Take.").studioHelper().fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("studio-rundown-takes")
        case .emptyStep:
            Button { if let n = nextStep { fill(n) } } label: {
                Label("This step is empty. Choose what it shows.", systemImage: "info.circle").font(StudioTheme.helper).foregroundStyle(StudioTheme.info)
                    .multilineTextAlignment(.leading)
            }.buttonStyle(.plain).accessibilityIdentifier("studio-rundown-takes")
        case .countdown(let seconds): StepCountdown(model: model, seconds: seconds, micros: run.nextInUs ?? 0)
        case nil: EmptyView()
        }
    }

    // MARK: the list

    @ViewBuilder private var list: some View {
        let shown = RundownRun.visibleRows(steps, compact: compact, expanded: showAll, editing: editing)
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            ForEach(shown, id: \.self) { i in
                let step = steps[i]
                StepRow(step: step, state: s, last: i == steps.count - 1, thumb: step.scene.flatMap { thumbs[$0] }, compact: compact, editing: editing,
                        open: openStep == step.id, canArm: run.canArm,
                        tap: { editing ? (openStep = openStep == step.id ? nil : step.id) : arm(step) },
                        fill: { fill(step) },
                        move: { to in Task { await model.moveCue(step.id, to: to) } },
                        duplicate: { Task { await duplicate(step) } }, remove: { removing = step },
                        drop: { id in Task { await model.moveCue(id, to: step.index) } },
                        count: steps.count, dragging: $dragging)
                    .modifier(AsksBeforeRemoving(step: step, active: !(editing && openStep == step.id), removing: $removing) { st in Task { await remove(st) } })
                if editing, openStep == step.id {
                    StepEditor(model: model, step: step, last: i == steps.count - 1, thumbs: thumbs, remote: remote,
                               duplicate: { Task { await duplicate(step) } }, removing: $removing, perform: { st in Task { await remove(st) } },
                               done: { openStep = nil })
                        .id(step.id)
                }
            }
            if shown.count < steps.count {
                Button(trf("All %lld steps", steps.count)) { showAll = true }.buttonStyle(StudioButtonStyle(.quiet)).padding(.leading, -StudioTheme.s1)
                    .accessibilityIdentifier("studio-rundown-all")
            }
        }
    }

    /// Under the list in edit mode: the fastest honest way to make a step, and an empty one.
    private var adders: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { Task { await addFromAir() } } label: { Label("Add what is on air now", systemImage: "plus") }
                .buttonStyle(StudioButtonStyle(.secondary, wide: compact)).accessibilityIdentifier("studio-cue-add")
            Button("Add an empty step") { Task { await addEmpty() } }.buttonStyle(StudioButtonStyle(.quiet)).padding(.leading, -StudioTheme.s1)
                .accessibilityIdentifier("studio-cue-add-empty")
        }
    }

    // MARK: what the buttons do

    /// A row tapped while running: it becomes Next and nothing goes on air. An older engine cannot choose the next step
    /// without running it, so there the tap does nothing (and the row is not offered as a button at all).
    private func arm(_ step: RundownStep) {
        guard run.canArm else { return }
        Task { await model.armCue(step.id) }
    }

    /// "Choose what it shows": edit mode, with this step's editor open.
    private func fill(_ step: RundownStep) { editing = true; openStep = step.id }

    private func added(since before: Set<String>) -> String? { model.state.cues.first { !before.contains($0.itemID) }?.itemID }

    private func addFromAir() async {
        let c = RundownCapture.step(from: s)
        let before = Set(s.cues.map(\.itemID))
        await model.addCues([(c.name, c.actions, nil)], after: openStep, together: false)
        if editing, let id = added(since: before) { openStep = id }
    }

    private func addEmpty() async {
        let before = Set(s.cues.map(\.itemID))
        let name = RundownCapture.free(trf("Step %lld", s.cues.count + 1), among: s.cues.map(\.name))
        await model.addCues([(name, [], nil)], after: openStep, together: false)
        if let id = added(since: before) { openStep = id }
    }

    /// The example's steps, named and empty, as one edit where the engine can (one Undo takes them away); then edit mode with
    /// the first one open, so the next thing to do is on screen.
    private func addExample(_ e: RundownExample) async {
        let before = Set(s.cues.map(\.itemID))
        await model.addCues(e.steps(hasClips: !s.clips.isEmpty).map { ($0, [], nil) }, together: run.canAddMany)
        choosingExample = false
        if let id = added(since: before) { editing = true; openStep = id }
    }

    private func duplicate(_ step: RundownStep) async {
        let before = Set(s.cues.map(\.itemID))
        let name = RundownCapture.free(trf("%@ copy", step.name), among: s.cues.map(\.name))
        await model.addCues([(name, step.actions, step.timerUs)], after: step.id, together: false)
        if let id = added(since: before) { openStep = id }
    }

    private func remove(_ step: RundownStep) async {
        await model.removeCue(step.id)
        if openStep == step.id { openStep = nil }
        if model.state.cues.isEmpty { editing = false }
    }
}

/// Removing a step asks first, and the question points at what it is about: the step's own Remove button when its editor is
/// open, else its row (a row's accessibility action "Remove"). This is the one place a step is removed from.
private struct AsksBeforeRemoving: ViewModifier {
    var step: RundownStep
    var active: Bool
    @Binding var removing: RundownStep?
    var perform: (RundownStep) -> Void
    func body(content: Content) -> some View {
        content.confirmationDialog(trf("Remove \"%@\"?", step.name),
                                   isPresented: Binding(get: { active && removing?.id == step.id }, set: { if !$0 { removing = nil } }),
                                   titleVisibility: .visible) {
            Button("Remove", role: .destructive) { removing = nil; perform(step) }
            Button("Cancel", role: .cancel) { removing = nil }
        } message: {
            Text(step.current
                 ? tr("The step leaves the rundown. Its scene, titles and clips stay in the project. Nothing changes on air.")
                 : tr("The step leaves the rundown. Its scene, titles and clips stay in the project."))
        }
    }
}

/// "Next in 8 s": the step that is on goes on by itself. Counted down locally between states; the button stays pressable.
private struct StepCountdown: View {
    @ObservedObject var model: StudioModel
    var seconds: Int
    var micros: Int64
    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.5)) { ctx in
            let gone = max(0, ctx.date.timeIntervalSince(model.stateStamp))
            let left = max(0, Int((Double(micros) / 1e6 - gone).rounded(.up)))
            Label(trf("Next in %lld s", min(seconds, left)), systemImage: "timer").font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted)
        }
        .accessibilityIdentifier("studio-rundown-takes")
    }
}

// MARK: a row

/// One step: its picture, number and name, what it will do in words, and "Now" (red) or "Next" (green) with the word, so
/// nothing depends on colour. Running: a tap makes it next and never puts it on air. Editing: a tap opens its editor.
private struct StepRow: View {
    var step: RundownStep
    var state: StudioState
    var last: Bool
    var thumb: CGImage?
    var compact: Bool
    var editing: Bool
    var open: Bool
    var canArm: Bool
    var tap: () -> Void
    var fill: () -> Void
    var move: (Int) -> Void
    var duplicate: () -> Void
    var remove: () -> Void
    /// Another step (by id) was dragged onto this row.
    var drop: (String) -> Void
    var count: Int
    @Binding var dragging: String?

    private var parts: [StepSummary.Part] { StepSummary.parts(step, in: state, last: last) }
    private var isEmpty: Bool { parts.first?.empty == true }
    private var onAir: Bool { step.current && RundownRun.nowIsOnAir(step, programScene: state.programScene) }
    private var stateWord: String? { step.current ? tr("Now") : step.next ? tr("Next") : nil }
    private var label: String { trf("Step %lld, %@", step.index + 1, step.name) }
    private var value: String { ([stateWord].compactMap { $0 } + [StepSummary.sentence(step, in: state, last: last)]).joined(separator: ", ") }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: StudioTheme.s1) {
                if editing && !compact { handle }
                main
                if editing { arrows }
            }
            // Running, an empty step says so with a way to fill it (a tap on the row itself makes it next, it does not open it).
            if isEmpty && !editing {
                Button(action: fill) {
                    Label("Does nothing yet. Choose what it shows.", systemImage: "info.circle").font(StudioTheme.helper).foregroundStyle(StudioTheme.info)
                        .multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain).padding(.top, StudioTheme.s0).accessibilityIdentifier("studio-cue-fill-" + step.id)
            }
        }
        .padding(StudioTheme.s1).frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
        .background(onAir ? StudioTheme.liveSoft : open ? StudioTheme.accentSoft : StudioTheme.surface2, in: shape)
        .overlay(shape.strokeBorder(onAir ? StudioTheme.liveText : step.next ? StudioTheme.ok : open ? StudioTheme.accent : StudioTheme.line, lineWidth: 1))
        .onDrop(of: [UTType.plainText], isTargeted: nil) { _ in
            guard editing, let id = dragging, id != step.id else { return false }
            dragging = nil
            drop(id)        // the dragged step goes where this row is
            return true
        }
    }

    /// The row itself: one element for a screen reader ("Step 2, Welcome", then Now or Next and what it does).
    @ViewBuilder private var main: some View {
        if editing || canArm {
            Button(action: tap) { content }.buttonStyle(.plain)
                .help(editing ? tr("Opens this step") : tr("Makes this step next"))
                .accessibilityElement(children: .ignore).accessibilityAddTraits(.isButton)
                .accessibilityLabel(label).accessibilityValue(value)
                .accessibilityHint(editing ? tr("Opens this step") : tr("Makes this step next"))
                .accessibilityActions { if editing { moreActions } }
                .accessibilityIdentifier("studio-cue-" + step.id)
        } else {
            content.accessibilityElement(children: .ignore).accessibilityLabel(label).accessibilityValue(value).accessibilityIdentifier("studio-cue-" + step.id)
        }
    }

    @ViewBuilder private var moreActions: some View {
        if step.index > 0 { Button("Move up") { move(step.index - 1) } }
        if step.index < count - 1 { Button("Move down") { move(step.index + 1) } }
        Button("Duplicate", action: duplicate)
        Button("Remove", action: remove)       // asks first, like the editor's button
    }

    private var content: some View {
        HStack(alignment: .center, spacing: StudioTheme.s1) {
            // Editing, the row makes room for its name: the picture is in the editor's scene tiles.
            if !editing { StepThumb(image: thumb, letter: sceneName?.first.map(String.init)) }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: StudioTheme.s0 + 2) {
                    Text(verbatim: "\(step.index + 1)").font(StudioTheme.helper.monospacedDigit()).foregroundStyle(StudioTheme.muted)
                    Text(step.name).font(StudioTheme.bodyStrong).foregroundStyle(StudioTheme.text).lineLimit(1)
                    Spacer(minLength: StudioTheme.s0)
                    stateMark
                }
                if !isEmpty || editing { summary }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
    }

    private var sceneName: String? { step.scene.flatMap { id in state.scenes.first { $0.itemID == id }?.name } }

    /// The words under the name, each with its small glyph, as one text so it wraps to two lines and then cuts.
    private var summary: some View {
        var text = Text(verbatim: "")
        for (i, p) in parts.enumerated() {
            if i > 0 { text = text + Text(verbatim: " · ") }
            text = text + Text(Image(systemName: p.glyph)) + Text(verbatim: "\u{00A0}" + p.text)      // the glyph stays with its words when the line wraps
        }
        return text.font(StudioTheme.helper).foregroundStyle(isEmpty ? StudioTheme.info : StudioTheme.muted)
            .lineLimit(2).multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
    }

    /// Now: a red dot while the step's scene is still on air, a hollow one after something else was taken by hand. Next: green.
    @ViewBuilder private var stateMark: some View {
        if let word = stateWord {
            HStack(spacing: StudioTheme.s0) {
                if step.current, !onAir { Circle().strokeBorder(StudioTheme.muted, lineWidth: 1.5).frame(width: 8, height: 8) }
                else { Circle().fill(step.current ? StudioTheme.liveText : StudioTheme.ok).frame(width: 8, height: 8) }
                Text(word).font(StudioTheme.pill).foregroundStyle(step.current ? (onAir ? StudioTheme.liveText : StudioTheme.muted) : StudioTheme.ok)
            }
            .fixedSize()
        }
    }

    /// Drag to reorder, where there is a pointer or room for it (iPad and Mac). On a phone the panel is a sheet that scrolls
    /// and drags itself, so there the arrows are the way.
    private var handle: some View {
        Image(systemName: "line.3.horizontal").font(.system(size: 14, weight: .medium)).foregroundStyle(StudioTheme.muted)
            .frame(width: 28, height: StudioTheme.iconButton).contentShape(Rectangle())
            .onDrag { dragging = step.id; return NSItemProvider(object: step.id as NSString) }
            .help("Drag to reorder").accessibilityHidden(true).accessibilityIdentifier("studio-cue-handle-" + step.id)
    }

    /// Up and down, for people who cannot drag and on a phone. A move that cannot be made is not drawn (its place is kept).
    private var arrows: some View {
        HStack(spacing: 0) {
            arrow("arrow.up", tr("Move up"), "studio-cue-up-", to: step.index - 1, shown: step.index > 0)
            arrow("arrow.down", tr("Move down"), "studio-cue-down-", to: step.index + 1, shown: step.index < count - 1)
        }
    }
    @ViewBuilder private func arrow(_ glyph: String, _ name: String, _ id: String, to: Int, shown: Bool) -> some View {
        if shown {
            Button { move(to) } label: { Image(systemName: glyph) }.buttonStyle(StudioIconButtonStyle())
                .help(name).accessibilityLabel(name).accessibilityIdentifier(id + step.id)
        } else {
            Color.clear.frame(width: StudioTheme.iconButton, height: StudioTheme.iconButton).accessibilityHidden(true)
        }
    }
}

/// A step's picture: the scene's thumbnail, its first letter until a picture has arrived, a dashed frame for no scene.
private struct StepThumb: View {
    var image: CGImage?
    var letter: String?
    var size = CGSize(width: 48, height: 27)
    var body: some View {
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous)
        Group {
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFill() }
            else if let letter { ZStack { StudioTheme.picture; Text(letter).font(StudioTheme.helperStrong).foregroundStyle(StudioTheme.muted) } }
            else { shape.strokeBorder(StudioTheme.line, style: StrokeStyle(lineWidth: 1, dash: [3, 3])) }
        }
        .frame(width: size.width, height: size.height).clipShape(shape).accessibilityHidden(true)
    }
}

// MARK: the step editor

/// What one step does, under its row. Every change is sent at once; there is no Save. What the editor cannot show is kept.
private struct StepEditor: View {
    @ObservedObject var model: StudioModel
    var step: RundownStep
    var last: Bool
    var thumbs: [String: CGImage]
    var remote: Bool
    var duplicate: () -> Void
    @Binding var removing: RundownStep?
    var perform: (RundownStep) -> Void
    var done: () -> Void
    @State private var name = ""
    @FocusState private var naming: Bool

    private var s: StudioState { model.state }
    /// A phone that is a remote cannot send this step's command back: the parts that rewrite the whole step are the computer's.
    private var computerOnly: Bool { StepEdit.computerOnly(step, remote: remote) }

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            field(tr("Name")) {
                TextField("Name", text: $name).studioField().focused($naming).onSubmit(rename)
                    .onChange(of: naming) { _, on in if !on { rename() } }
                    .accessibilityIdentifier("studio-step-name")
            }
            if computerOnly {
                Text("This step sends a command, so the rest of it is edited on the computer.").studioHelper().fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("studio-step-computer")
            } else { scenes }
            layouts
            if !computerOnly { titles }
            clips
            mark
            if !computerOnly && !last { auto }
            also
            footer
        }
        .padding(StudioTheme.s15).frame(maxWidth: .infinity, alignment: .leading)
        .background(StudioTheme.bg, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous).strokeBorder(StudioTheme.line, lineWidth: 1))
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-step-editor")
        .onAppear { name = step.name }
        .onChange(of: step.name) { _, new in if !naming { name = new } }
        .onDisappear(perform: rename)
    }

    private func field<C: View>(_ label: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0 + 2) { Text(label).studioHelper(); content() }
    }
    private func strip<C: View>(@ViewBuilder _ content: () -> C) -> some View {
        ScrollView(.horizontal, showsIndicators: false) { HStack(spacing: StudioTheme.s1) { content() } }
    }
    private func chip(_ title: String, on: Bool, id: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action).buttonStyle(StudioButtonStyle(.secondary, selected: on)).accessibilityAddTraits(on ? .isSelected : [])
            .accessibilityIdentifier(id)
    }

    private func rename() {
        let n = name.trimmingCharacters(in: .whitespaces)
        guard !n.isEmpty, n != step.name else { return }
        Task { await model.renameCue(step.id, to: n) }
    }

    /// Scene, by its picture. "No change" first: a step need not change the scene at all.
    private var scenes: some View {
        field(tr("Scene")) {
            strip {
                sceneTile(nil, tr("No change"))
                ForEach(s.stripScenes) { sc in sceneTile(sc.itemID, sc.name) }
            }
        }
    }
    private func sceneTile(_ id: String?, _ title: String) -> some View {
        let on = step.scene == id
        let shape = RoundedRectangle(cornerRadius: StudioTheme.rXs, style: .continuous)
        return Button { Task { await model.setCueActions(step.id, StepEdit.settingScene(id, in: step.actions)) } } label: {
            VStack(spacing: StudioTheme.s0) {
                StepThumb(image: id.flatMap { thumbs[$0] }, letter: id == nil ? nil : title.first.map(String.init), size: CGSize(width: 96, height: 54))
                    .overlay(shape.strokeBorder(on ? StudioTheme.accent : .clear, lineWidth: 2))
                Text(title).font(StudioTheme.helper).foregroundStyle(on ? StudioTheme.accent : StudioTheme.text).lineLimit(1).frame(maxWidth: 96)
            }
        }
        .buttonStyle(.plain).accessibilityLabel(title).accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("studio-step-scene-" + (id ?? "none"))
    }

    private var layouts: some View {
        field(tr("Layout")) {
            strip {
                chip(tr("No change"), on: step.layout == nil, id: "studio-step-layout-none") { setLayout(nil) }
                ForEach(s.stepLayouts, id: \.id) { l in chip(l.name, on: step.layout == l.id, id: "studio-step-layout-" + l.id) { setLayout(l.id) } }
            }
            // The engine writes the layout onto the scene: it is not put back when the show moves on.
            if step.layout != nil { Text("Changes this scene's layout until it is changed again.").studioHelper().fixedSize(horizontal: false, vertical: true) }
        }
    }
    private func setLayout(_ id: String?) { Task { await model.press("cue_layout", arg: ["index": step.index, "layout": id as Any? ?? NSNull()]) } }

    /// Titles: leave them alone, or say which are up. A project with none says where to make one, so a step called
    /// "Opening title" is not left with an editor that cannot do it.
    @ViewBuilder private var titles: some View {
        let all = s.stepTitles
        let set = StepEdit.titles(in: step.actions)
        field(tr("Titles")) {
            if all.isEmpty { Text("Add a title in Titles to show it from a step.").studioHelper().fixedSize(horizontal: false, vertical: true) }
            else {
                StudioSwitch(tr("Set the titles"), isOn: Binding(get: { set != nil }, set: { on in
                    sendTitles(on ? all.map { ($0.id, $0.on) } : nil)
                })).accessibilityIdentifier("studio-step-titles-set")
                if let set {
                    ForEach(all, id: \.id) { t in
                        StudioSwitch(t.name, isOn: Binding(get: { set[t.id] ?? false }, set: { on in
                            sendTitles(all.map { ($0.id, $0.id == t.id ? on : (set[$0.id] ?? false)) })
                        })).accessibilityIdentifier("studio-step-title-" + t.id)
                    }
                    Text("Titles that are on show. The rest hide.").studioHelper()
                } else { Text("Titles stay as they are.").studioHelper() }
            }
        }
    }
    private func sendTitles(_ titles: [(id: String, on: Bool)]?) { Task { await model.setCueActions(step.id, StepEdit.settingTitles(titles, in: step.actions)) } }

    static let clipOps: [(String, String)] = [("play", "Play"), ("pause", "Pause"), ("stop", "Stop"), ("restart", "Restart")]
    @ViewBuilder private var clips: some View {
        let chosen = step.clip
        field(tr("Clip")) {
            if s.clips.isEmpty { Text("Add a video in Media to play it from a step.").studioHelper().fixedSize(horizontal: false, vertical: true) }
            else {
                strip {
                    chip(tr("No clip"), on: chosen == nil, id: "studio-step-clip-none") { setClip(nil, "play") }
                    ForEach(s.clips) { c in chip(c.name, on: chosen?.id == c.id, id: "studio-step-clip-" + c.id) { setClip(c.id, chosen?.op ?? "play") } }
                }
                if let chosen {
                    strip { ForEach(Self.clipOps, id: \.0) { op, title in chip(tr(title), on: chosen.op == op, id: "studio-step-clip-op-" + op) { setClip(chosen.id, op) } } }
                }
            }
        }
    }
    private func setClip(_ clip: String?, _ op: String) {
        Task { await model.press("cue_media", arg: clip.map { ["index": step.index, "op": op, "clip": $0] as [String: Any] } ?? ["index": step.index, "op": NSNull()]) }
    }

    /// Brand mark: only when the project has one. "No change" is the usual answer.
    @ViewBuilder private var mark: some View {
        if !s.bugMarks.isEmpty {
            field(tr("Brand mark")) {
                HStack(spacing: StudioTheme.s1) {
                    chip(tr("No change"), on: step.mark == nil, id: "studio-step-mark-none") { setMark(nil) }
                    chip(tr("Show"), on: step.mark == true, id: "studio-step-mark-show") { setMark(true) }
                    chip(tr("Hide"), on: step.mark == false, id: "studio-step-mark-hide") { setMark(false) }
                }
                .accessibilityElement(children: .contain).accessibilityIdentifier("studio-step-mark")
            }
        }
    }
    private func setMark(_ on: Bool?) { Task { await model.press("cue_bug", arg: ["index": step.index, "on": on as Any? ?? NSNull()]) } }

    /// "Go on by itself": the following step runs this long after this one. Not offered on the last step (nothing follows).
    private var auto: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s0 + 2) {
            StudioSwitch(tr("Go on by itself"), isOn: Binding(get: { step.timerUs != nil }, set: { on in setTimer(on ? 10 : nil) }))
                .accessibilityIdentifier("studio-step-auto")
            if let sec = step.timerSeconds {
                Stepper(value: Binding(get: { sec }, set: { setTimer($0) }), in: 1...3600) {
                    Text(trf("After %lld s", sec)).font(StudioTheme.body.monospacedDigit()).foregroundStyle(StudioTheme.text)
                }
                .accessibilityIdentifier("studio-step-auto-seconds")
                Text("The show goes on to the next step after this long.").studioHelper()
            }
        }
    }
    private func setTimer(_ seconds: Int?) { Task { await model.setCueTimer(step.id, actions: step.actions, seconds: seconds) } }

    /// What the step does that is not edited here: shown, and kept through every edit.
    @ViewBuilder private var also: some View {
        let kept = StepSummary.kept(step, in: s)
        if !kept.isEmpty {
            field(tr("Also does")) {
                ForEach(Array(kept.enumerated()), id: \.offset) { _, p in
                    Label(p.text, systemImage: p.glyph).font(StudioTheme.helper).foregroundStyle(StudioTheme.text)
                }
            }
            .accessibilityElement(children: .combine).accessibilityIdentifier("studio-step-also")
        }
    }

    private var footer: some View {
        HStack(spacing: StudioTheme.s1) {
            if !computerOnly {
                Button("Duplicate", action: duplicate).buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-step-duplicate")
            }
            Button("Remove step") { removing = step }.buttonStyle(StudioButtonStyle(.destructive)).accessibilityIdentifier("studio-cue-remove-" + step.id)
                .modifier(AsksBeforeRemoving(step: step, active: true, removing: $removing, perform: perform))
            Spacer(minLength: 0)
            // "Close", not "Done": the run bar's Finish editing is a few rows above, and one word must not do two things.
            Button("Close", action: done).buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-step-done")
        }
    }
}

/// Buttons in a row that wraps when the row is full (the examples on a narrow phone, in a long language).
struct StudioFlow: Layout {
    var spacing: CGFloat = StudioTheme.s1

    static func place(sizes: [CGSize], width: CGFloat, spacing: CGFloat) -> (points: [CGPoint], size: CGSize) {
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, widest: CGFloat = 0
        var points: [CGPoint] = []
        for sz in sizes {
            if x > 0, x + sz.width > width { x = 0; y += row + spacing; row = 0 }
            points.append(CGPoint(x: x, y: y))
            x += sz.width + spacing; row = max(row, sz.height); widest = max(widest, x - spacing)
        }
        return (points, CGSize(width: widest, height: y + row))
    }
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        Self.place(sizes: subviews.map { $0.sizeThatFits(.unspecified) }, width: proposal.width ?? .infinity, spacing: spacing).size
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let placed = Self.place(sizes: subviews.map { $0.sizeThatFits(.unspecified) }, width: bounds.width, spacing: spacing)
        for (v, p) in zip(subviews, placed.points) { v.place(at: CGPoint(x: bounds.minX + p.x, y: bounds.minY + p.y), proposal: .unspecified) }
    }
}

// MARK: follow speech

/// Follow speech: the slides move as the words are spoken or sung. It is a slides feature that lives under the rundown; until
/// the words of the slides are loaded it is one closed row that says what it is for, with nothing that looks as if it runs.
struct FollowSpeechCard: View {
    @ObservedObject var model: StudioModel
    @State private var pasted = ""
    @State private var songs = true
    @State private var settingUp: Bool

    init(model: StudioModel, settingUp: Bool = false) { self.model = model; _settingUp = State(initialValue: settingUp) }

    private var s: StudioState { model.state }

    var body: some View {
        if let f = s.follow {
            if f.raw["loaded"]?.bool ?? false { loaded(f) }
            else if settingUp { setUp(f) }
            else { closed }
        } else { StudioCard(tr("Follow speech")) { Text("Follow speech is not available.").studioHelper() } }
    }

    /// No words loaded: what it is for and one quiet way in. No switch, no state, no slider.
    private var closed: some View {
        StudioCard {
            HStack(alignment: .top, spacing: StudioTheme.s15) {
                Image(systemName: "waveform").font(.system(size: 17)).foregroundStyle(StudioTheme.muted).frame(width: 24, height: 22).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Follow speech").studioCardTitle()
                    Text("Moves your slides as you speak. Add the words of your slides to use it.").studioHelper().fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                Button("Set up") { settingUp = true }.buttonStyle(StudioButtonStyle(.quiet)).fixedSize().accessibilityIdentifier("studio-follow-setup")
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("studio-follow-closed")
    }

    /// "Set up", still no words: only what to do first.
    private func setUp(_ f: StudioItem) -> some View {
        StudioCard(tr("Follow speech"), trailing: Button("Close") { settingUp = false }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-follow-setup-done")) {
            Text("Moves your slides as you speak. Add the words of your slides to use it.").studioHelper().fixedSize(horizontal: false, vertical: true)
            problems(f)
            listening(f)
            words
        }
    }

    @ViewBuilder private func problems(_ f: StudioItem) -> some View {
        if let e = f.raw["refusal"]?.string, !e.isEmpty { Text(tr(e)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
        if let e = f.raw["error"]?.string, !e.isEmpty { Text(tr(e)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
    }
    @ViewBuilder private func listening(_ f: StudioItem) -> some View {
        if !ready(f), f.raw["canInstall"]?.bool != false { installCard(f) }
        else if !ready(f) { Text("Speech recognition is not available on this device.").studioHelper() }
    }

    /// Words loaded: the card as it works, with the words as a closed group at the bottom for replacing them.
    private func loaded(_ f: StudioItem) -> some View {
        StudioCard(tr("Follow speech")) {
            let state = f.raw["state"]?.string ?? "off"
            let armed = state != "off"
            Toggle("Advance slides as the words are spoken", isOn: Binding(get: { armed }, set: { v in Task { await model.press("follow_arm", arg: v) } }))
                .disabled(!ready(f))
                .accessibilityIdentifier("studio-follow-arm")
            Text(tr(["off": "Off", "armed": "Armed: following", "paused": "Paused: you took over"][state] ?? state))
                .studioHelper().accessibilityIdentifier("studio-follow-state")
            problems(f)
            listening(f)
            let believed = Int(f.raw["believed"]?.double ?? 0), total = Int(f.raw["total"]?.double ?? 0)
            Text("Slide \(believed + 1) of \(total)").font(StudioTheme.bodyStrong).accessibilityIdentifier("studio-follow-position")
            if let line = f.raw["line"]?.string { Text("“\(line)”").font(StudioTheme.panelTitle).accessibilityIdentifier("studio-teleprompter") }
            let conf = f.raw["confidence"]?.double ?? 0
            HStack { ProgressView(value: conf).tint(StudioTheme.accent); Text("\(Int(conf * 100))%").font(StudioTheme.helper.monospacedDigit()) }
                .accessibilityIdentifier("studio-follow-confidence")
            if let why = f.raw["lastMove"]?["why"]?.string { Text("Last move: \(tr(why))").studioHelper() }
            HStack(spacing: StudioTheme.s1) {
                Button("Back one") { Task { await model.press("slides_prev") } }.buttonStyle(StudioButtonStyle(.secondary))
                Button("Next slide") { Task { await model.press("slides_next") } }.buttonStyle(StudioButtonStyle(.secondary))
            }
            if (f.raw["undoUntilMs"]?.double ?? 0) > 0 {
                Button("Undo the last move") { Task { await model.press("follow_undo") } }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-follow-undo")
            }
            if let sens = s.option("follow_sensitivity") {
                VStack(alignment: .leading, spacing: 2) {
                    HStack { Text("Sensitivity").studioHelper(); Spacer(); Text("\(Int(sens.number * 100))%").font(StudioTheme.helper.monospacedDigit()) }
                    Slider(value: Binding(get: { sens.number }, set: { v in Task { await model.press("follow_sensitivity", arg: v) } }), in: 0...1)
                        .accessibilityIdentifier("studio-follow-sensitivity").accessibilityLabel("Sensitivity")
                    if let h = sens.hint { Text(tr(h)).studioHelper() }
                }
            }
            DisclosureGroup("Words to follow") { words.padding(.top, StudioTheme.s1) }
        }
    }

    /// The words of the slides: sung or spoken, pasted, a blank line between slides.
    private var words: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("What is being followed").studioHelper()
            Picker("What is being followed", selection: $songs) { Text("Sung words").tag(true); Text("Spoken words").tag(false) }.pickerStyle(.segmented).labelsHidden()
                .accessibilityIdentifier("studio-follow-mode")
            TextEditor(text: $pasted).frame(minHeight: 110).scrollContentBackground(.hidden)
                .background(StudioTheme.surface2, in: RoundedRectangle(cornerRadius: StudioTheme.rSm, style: .continuous))
                .accessibilityIdentifier("studio-follow-text")
            Button("Load these slides") {
                let slides = StudioView.slides(from: pasted)
                Task { await model.press("follow_load", arg: ["mode": songs ? "songs" : "speech", "slides": slides]) }
            }.buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-follow-load")
            Text("A blank line starts a new slide. Nothing is bundled with SnapEye.").studioHelper()
        }
    }

    /// Whether Follow speech has something to listen with: an installed engine, or the host's own recogniser.
    private func ready(_ f: StudioItem) -> Bool { (f.raw["hasModel"]?.bool ?? false) || f.raw["speech"]?.string == "external" }

    private func installCard(_ f: StudioItem) -> some View {
        let i = f.raw["install"]
        let phase = i?["phase"]?.string ?? "idle"
        let busy = ["downloading", "verifying", "unpacking"].contains(phase)
        return VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("No speech engine is installed yet. It downloads once, about the size of a photo album, and stays on this device.")
                .studioHelper()
            if busy {
                let done = i?["done"]?.double ?? 0, total = i?["total"]?.double ?? 0
                ProgressView(value: total > 0 ? done / total : nil)
                    .accessibilityIdentifier("studio-install-progress")
                Text(tr(phase == "verifying" ? "Checking the download" : phase == "unpacking" ? "Unpacking" : "Downloading")).studioHelper()
            } else if (f.raw["canInstall"]?.bool ?? true) {
                Button(tr(phase == "failed" ? "Try again" : "Install the speech engine")) { Task { await model.press("follow_install") } }
                    .buttonStyle(StudioButtonStyle(.secondary)).accessibilityIdentifier("studio-follow-install")
            }
            if phase == "failed", let e = i?["error"]?.string { Text(tr(e)).font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText) }
        }
    }
}
