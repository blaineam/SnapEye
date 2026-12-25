import SwiftUI

/// Editing one mixer channel: solo, pan, monitor, rename, remove, a missing-device badge, the plug-in list and the clean-up detail.
/// Every control that depends on an engine feature appears only when the engine's state offers it (an option, or a field on the
/// channel item), so an older engine shows the controls it has and nothing dead.
struct ChannelEditor: View {
    @ObservedObject var model: StudioModel
    var ch: StudioItem
    @State private var renaming = false
    @State private var newName = ""
    var s: StudioState { model.state }

    @State private var removing = false

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            if ch.raw["device_state"]?.string == "missing" {
                Label("Input device missing", systemImage: "exclamationmark.triangle.fill")
                    .font(StudioTheme.helperStrong).foregroundStyle(StudioTheme.liveText)
                    .accessibilityIdentifier("studio-channel-missing-" + ch.itemID)
            }
            if ch.raw["device_state"]?.string == "unassigned" {
                Text("No input chosen yet").studioHelper().accessibilityIdentifier("studio-channel-unassigned-" + ch.itemID)
            }
            HStack(spacing: StudioTheme.s1) {
                let solo = ch.raw["solo"]?.bool == true
                Button("Solo") { Task { await model.press("solo:" + ch.itemID) } }
                    .buttonStyle(StudioButtonStyle(.secondary, selected: solo)).fixedSize().accessibilityIdentifier("studio-solo-" + ch.itemID)
                    .accessibilityValue(tr(solo ? "soloed" : "off"))
                Spacer(minLength: 0)
                Button { newName = ch.name; renaming.toggle() } label: { Image(systemName: "pencil") }
                    .buttonStyle(StudioIconButtonStyle(selected: renaming)).help("Rename").accessibilityLabel("Rename").accessibilityIdentifier("studio-rename-" + ch.itemID)
                if ch.raw["removable"]?.bool != false {
                    Button { removing = true } label: { Image(systemName: "trash") }
                        .buttonStyle(StudioIconButtonStyle(destructive: true)).help("Remove channel").accessibilityLabel("Remove channel").accessibilityIdentifier("studio-remove-" + ch.itemID)
                }
            }
            if let m = s.option("monitor:" + ch.itemID) {
                Toggle("Send to headphones", isOn: Binding(get: { m.number >= 0.5 }, set: { v in Task { await model.set(m.id, v ? 1.0 : 0.0) } }))
                    .accessibilityIdentifier("studio-monitor-" + ch.itemID)
            }
            if renaming {
                HStack(spacing: StudioTheme.s1) {
                    TextField("Name", text: $newName).studioField().accessibilityIdentifier("studio-rename-field-" + ch.itemID)
                    Button("Save") { Task { await model.press("channel_rename", arg: ["id": ch.itemID, "name": newName]); renaming = false } }
                        .buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-rename-save-" + ch.itemID)
                }
            }
            if let p = s.option("pan:" + ch.itemID) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack { Text("Pan").studioHelper(); Spacer(); Text(Self.panText(p.number)).font(StudioTheme.helper.monospacedDigit()) }
                    Slider(value: Binding(get: { p.number }, set: { v in Task { await model.set(p.id, v) } }), in: (p.min ?? -100)...(p.max ?? 100))
                        .accessibilityIdentifier("studio-pan-" + ch.itemID).accessibilityLabel("Pan")
                }
            }
            // The built-in clean-up (slot 0) is the "Clean up this microphone" switch above, not a second control here.
            if let slots = ch.raw["slots"]?.array?.filter({ $0["builtin"]?.bool != true }), !slots.isEmpty {
                VStack(alignment: .leading, spacing: StudioTheme.s0) {
                    Text("Plug-ins").studioHelper()
                    ForEach(Array(slots.enumerated()), id: \.offset) { i, slot in
                        let n = slot["slot"]?.double.map { Int($0) } ?? i
                        let bypass = slot["bypass"]?.bool ?? false
                        HStack(spacing: StudioTheme.s1) {
                            // The switch is labelled by the plug-in's name; on means it is working.
                            Toggle(slot["name"]?.string ?? tr("Plug-in"), isOn: Binding(get: { !bypass }, set: { on in Task { await model.press("plugin_bypass", arg: ["channel": ch.itemID, "slot": n, "on": !on]) } }))
                                .accessibilityIdentifier("studio-plugin-on-\(ch.itemID)-\(n)")
                            Button { Task { await model.press("plugin_remove", arg: ["channel": ch.itemID, "slot": n]) } } label: { Image(systemName: "xmark") }
                                .buttonStyle(StudioIconButtonStyle()).help("Remove plug-in").accessibilityLabel("Remove plug-in").accessibilityIdentifier("studio-plugin-remove-\(ch.itemID)-\(n)")
                        }
                    }
                }
            }
            if let list = s.items("plugin_catalog").first?.raw["plugins"]?.array, !list.isEmpty, ch.raw["slots"] != nil {
                Menu {
                    ForEach(Array(list.enumerated()), id: \.offset) { _, p in
                        if let pid = p["id"]?.string {
                            Button([p["name"]?.string, p["vendor"]?.string.map { "(\($0))" }].compactMap { $0 }.joined(separator: " ")) {
                                Task { await model.press("plugin_add", arg: ["channel": ch.itemID, "plugin": pid]) }
                            }
                        }
                    }
                } label: { Text("+ Plugin").font(StudioTheme.button) }
                .fixedSize().accessibilityIdentifier("studio-plugin-add-" + ch.itemID)
            }
            if let c = s.cleanup(for: ch.itemID) { CleanupDetail(model: model, channel: ch.itemID, cleanup: c) }
        }
        .confirmationDialog(trf("Remove \"%@\"?", ch.name), isPresented: $removing, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { Task { await model.press("channel_remove", arg: ["id": ch.itemID]) } }
            Button("Cancel", role: .cancel) {}
        }
    }

    static func panText(_ v: Double) -> String { v == 0 ? tr("Centre") : v < 0 ? trf("L %lld", Int(-v)) : trf("R %lld", Int(v)) }
}

/// Whether a channel's clean-up is working, and what switching it asks the engine. It is working when it is not bypassed and
/// at least one of the everyday treatments is on.
enum CleanupSwitch {
    static let features = ["noise", "level", "tone"]
    static func isOn(_ cleanup: StudioItem) -> Bool {
        cleanup.raw["bypass"]?.bool != true && features.contains { cleanup.raw["features"]?[$0]?["on"]?.bool == true }
    }
    static func presses(on: Bool, channel: String, cleanup: StudioItem) -> [(id: String, arg: [String: Any])] {
        if !on { return [("cleanup_bypass", ["id": channel, "on": true])] }      // keeps what each treatment was set to
        var out: [(String, [String: Any])] = [("cleanup_bypass", ["id": channel, "on": false])]
        if !features.contains(where: { cleanup.raw["features"]?[$0]?["on"]?.bool == true }) {
            out += features.map { ("cleanup_feature", ["id": channel, "feature": $0, "on": true]) }
        }
        return out
    }
}

/// The clean-up block in detail: the A/B switch and each feature's strength.
struct CleanupDetail: View {
    @ObservedObject var model: StudioModel
    var channel: String
    var cleanup: StudioItem
    @State private var open = false
    static let features: [(String, String)] = [("noise", "Noise"), ("level", "Level"), ("tone", "Tone"), ("hum", "Hum"), ("gate", "Gate"), ("deess", "De-ess"), ("room", "Room")]

    var body: some View {
        DisclosureGroup("Clean-up detail", isExpanded: $open) {
            Toggle("Compare with the original (bypass)", isOn: Binding(get: { cleanup.raw["bypass"]?.bool ?? false }, set: { v in Task { await model.press("cleanup_bypass", arg: ["id": channel, "on": v]) } }))
                .accessibilityIdentifier("studio-cleanup-bypass-" + channel)
            ForEach(Self.features, id: \.0) { key, title in
                if let f = cleanup.raw["features"]?[key] {
                    VStack(alignment: .leading, spacing: 2) {
                        Toggle(tr(title), isOn: Binding(get: { f["on"]?.bool ?? false }, set: { v in Task { await model.press("cleanup_feature", arg: ["id": channel, "feature": key, "on": v]) } }))
                            .accessibilityIdentifier("studio-cleanup-\(key)-" + channel)
                        if f["on"]?.bool == true {
                            Slider(value: Binding(get: { f["strength"]?.double ?? 0.5 }, set: { v in Task { await model.press("cleanup_strength", arg: ["id": channel, "feature": key, "value": v]) } }), in: 0...1)
                                .accessibilityIdentifier("studio-cleanup-strength-\(key)-" + channel).accessibilityLabel(trf("%@ strength", tr(title)))
                        }
                    }
                }
            }
        }
        .font(StudioTheme.helper).tint(StudioTheme.accent).accessibilityIdentifier("studio-cleanup-detail-" + channel)
    }
}

/// Add a channel: choose the input and the channel is there, named after the input as the system names it. Nothing is typed;
/// renaming stays on the channel (its pencil). A device with several inputs offers each one, and each pair, by number.
struct AddChannelSheet: View {
    @ObservedObject var model: StudioModel
    var host: any StudioAudioInputHost
    var done: () -> Void

    /// One thing that can be added: a device, or one input (or a pair) of a device with several. `channels` are 0-based.
    struct Choice: Identifiable, Equatable {
        var device: String
        var channels: [Int]
        var name: String
        var id: String { device + ":" + channels.map(String.init).joined(separator: "+") }
    }

    /// The engine takes channel names of up to this many characters.
    static let nameLimit = 40

    /// What the connected inputs offer, in the order the system lists them: a device with one input is one choice under its own
    /// name; a device with several offers each input and each neighbouring pair (mixed into one channel). A device that is not
    /// connected is not offered.
    static func choices(_ devices: [AudioInputDevice]) -> [Choice] {
        devices.filter { $0.available && $0.channels > 0 }.flatMap { d -> [Choice] in
            let n = min(d.channels, 16)
            guard n > 1 else { return [Choice(device: d.id, channels: [0], name: fitted(d.name, room: nameLimit))] }
            let singles = (0..<n).map { Choice(device: d.id, channels: [$0], name: name(d.name, inputs: [$0])) }
            let pairs = stride(from: 0, to: n - 1, by: 2).map { Choice(device: d.id, channels: [$0, $0 + 1], name: name(d.name, inputs: [$0, $0 + 1])) }
            return singles + pairs
        }
    }

    /// "USB Interface, input 3" or "USB Interface, inputs 1 and 2": the input's name with its number in plain words.
    static func name(_ device: String, inputs: [Int]) -> String {
        let key = inputs.count > 1 ? "%@, inputs %lld and %lld" : "%@, input %lld"
        func make(_ d: String) -> String { inputs.count > 1 ? trf(key, d, inputs[0] + 1, inputs[1] + 1) : trf(key, d, inputs[0] + 1) }
        let extra = make("").count
        return make(fitted(device, room: max(1, nameLimit - extra)))
    }

    private static func fitted(_ text: String, room: Int) -> String {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.count <= room ? (t.isEmpty ? tr("Input") : t) : String(t.prefix(room)).trimmingCharacters(in: .whitespaces)
    }

    /// The name a new channel gets: the input's own, and with a number after it when a channel is already called that
    /// ("iPhone Microphone", then "iPhone Microphone 2").
    static func channelName(_ base: String, existing: [String]) -> String {
        guard existing.contains(base) else { return base }
        var n = 2
        while true {
            let tail = " \(n)"
            let name = fitted(base, room: nameLimit - tail.count) + tail
            if !existing.contains(name) { return name }
            n += 1
        }
    }

    private var offered: [Choice] { Self.choices(host.devices) }

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            Text("Add a microphone or input").font(StudioTheme.panelTitle).foregroundStyle(StudioTheme.text)
            if offered.isEmpty {
                Text("No microphone or sound input is connected.").studioHelper().accessibilityIdentifier("studio-addchannel-none")
            } else {
                Text("Choose one and its channel is added under the input's name. To call it something else, use the pencil on the channel.").studioHelper()
                ScrollView {
                    VStack(spacing: StudioTheme.s1) {
                        ForEach(Array(offered.enumerated()), id: \.element.id) { i, c in
                            Button(c.name) { add(c) }.buttonStyle(StudioButtonStyle(.secondary, wide: true)).accessibilityIdentifier("studio-addchannel-input-\(i)")
                        }
                    }
                }
                .scrollBounceBehavior(.basedOnSize).frame(maxHeight: 320)
            }
            HStack {
                Spacer()
                Button("Cancel") { done() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-addchannel-cancel")
            }
        }
        .padding(StudioTheme.s3).frame(minWidth: 320)
        .font(StudioTheme.body).foregroundStyle(StudioTheme.text).tint(StudioTheme.accent)
    }

    /// What the engine is asked for one choice: a unique id from the name, the name, and the input (its channels 1-based).
    static func request(_ c: Choice, channels existing: [StudioItem]) -> [String: Any] {
        let name = channelName(c.name, existing: existing.map(\.name))
        return ["id": channelID(for: name, existing: Set(existing.map(\.itemID))), "name": name, "channels": 1,
                "input": ["device": c.device, "channels": c.channels.prefix(2).map { $0 + 1 }]]
    }

    func add(_ c: Choice) {
        let arg = Self.request(c, channels: model.state.channels)
        if host.selectedDeviceID != c.device { host.select(deviceID: c.device) }
        Task { await model.press("channel_add", arg: arg); done() }
    }

    /// The longest channel id the engine takes (1 to 32 of a-z, 0-9, - and _; studio-audio-rt `valid_id`).
    static let idLimit = 32

    /// A unique channel id from a name, always one the engine takes: the input names come from the system in the person's
    /// language ("Micrófono del iPhone", "iPhoneのマイク", "…, Eingänge 1 und 2"), so letters are written in Latin without
    /// accents, anything else becomes "-", and the id is cut to fit with room for its "-2".
    static func channelID(for name: String, existing: Set<String>) -> String {
        let latin = (name.applyingTransform(.toLatin, reverse: false) ?? name)
            .folding(options: [.diacriticInsensitive, .caseInsensitive, .widthInsensitive], locale: Locale(identifier: "en_US_POSIX"))
            .lowercased()
        let mapped = String(latin.unicodeScalars.map { s -> Character in
            ("a"..."z").contains(s) || ("0"..."9").contains(s) ? Character(s) : "-"
        })
        let base = mapped.split(separator: "-").joined(separator: "-")
        let b = base.isEmpty ? "channel" : base
        func cut(_ s: String, _ room: Int) -> String {
            var t = String(s.prefix(room))
            while t.hasSuffix("-") { t.removeLast() }
            return t
        }
        let first = cut(b, idLimit)
        if !existing.contains(first) { return first }
        var n = 2
        while true {
            let tail = "-\(n)"
            let id = cut(b, idLimit - tail.count) + tail
            if !existing.contains(id) { return id }
            n += 1
        }
    }
}

/// The mixer with no channels: one quiet line and the one thing to do. Where this screen cannot reach the inputs (a remote of
/// another computer's Studio) the line stands alone.
struct MixerEmptyCard: View {
    @ObservedObject var model: StudioModel
    var host: (any StudioAudioInputHost)?
    @State private var adding = false

    var body: some View {
        StudioCard {
            Text("No sound inputs yet.").studioHelper().accessibilityIdentifier("studio-mixer-empty")
            if let host {
                Button("Add a microphone or input") { adding = true }
                    .buttonStyle(StudioButtonStyle(.primary, wide: true)).accessibilityIdentifier("studio-mixer-add-input")
                    .sheet(isPresented: $adding) { AddChannelSheet(model: model, host: host) { adding = false }.studioSheet() }
            }
        }
    }
}

/// The input-device status line under the mixer, and the Add channel button.
/// "Mic delay": one row under the input picker. A slider in steps of 10 ms from -300 to +500 and the way back to the automatic
/// alignment; the value is kept across launches and sent to the engine by the host.
struct MicDelayRow: View {
    var host: any StudioAudioInputHost
    @State private var ms = 0
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            HStack(spacing: StudioTheme.s1) {
                Text("Mic delay").font(StudioTheme.helper.weight(.semibold))
                Spacer(minLength: 0)
                Text(trf("%@ ms", MicDelay.signed(ms))).font(StudioTheme.helper.monospacedDigit()).accessibilityIdentifier("studio-mic-delay-value")
                if ms != 0 { Button("Automatic") { set(0) }.buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-mic-delay-reset") }
            }
            Slider(value: Binding(get: { Double(ms) }, set: { set(MicDelay.snapped($0)) }),
                   in: Double(MicDelay.range.lowerBound)...Double(MicDelay.range.upperBound), step: Double(MicDelay.step))
                .accessibilityLabel("Mic delay").accessibilityValue(trf("%@ ms", MicDelay.signed(ms))).accessibilityIdentifier("studio-mic-delay")
            Text("Moves the microphone later (plus) or earlier (minus) against the picture in what is recorded and streamed. 0 is the automatic alignment. Raise it if the voice is heard before the lips move, lower it if after.").studioHelper()
        }
        .onAppear { if !loaded { loaded = true; ms = host.micDelayMs } }
    }

    private func set(_ v: Int) {
        let v = MicDelay.clamp(v)
        guard v != ms else { return }
        ms = v; host.setMicDelay(ms: v)
    }
}

struct AudioInputsCard: View {
    @ObservedObject var model: StudioModel
    var host: any StudioAudioInputHost
    /// The Add channel button. An empty mixer has its own, single action above this card instead.
    var offersAdd = true
    @State private var adding = false
    @State private var tick = 0

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s1) {
            Text("Input").studioHelper()
            HStack(spacing: StudioTheme.s1) {
                Picker("Input", selection: Binding(get: { host.selectedDeviceID ?? "" }, set: { host.select(deviceID: $0.isEmpty ? nil : $0); tick += 1 })) {
                    Text("None").tag("")
                    ForEach(host.devices) { Text($0.available ? $0.name : trf("%@ (not connected)", $0.name)).tag($0.id) }
                }.labelsHidden().accessibilityLabel("Input").accessibilityIdentifier("studio-input-device")
                Spacer(minLength: 0)
                if offersAdd { Button("Add channel") { adding = true }.buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-add-channel") }
            }
            if host.offersMicDelay { MicDelayRow(host: host) }
            switch host.state {
            case .ok: EmptyView()
            case .missing: Label("The chosen input device is not connected. Sound resumes when it is back.", systemImage: "exclamationmark.triangle.fill")
                    .font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).accessibilityIdentifier("studio-input-missing")
            case .denied: Label("SnapEye is not allowed to use the microphone. Allow it in System Settings, Privacy & Security.", systemImage: "mic.slash.fill")
                    .font(StudioTheme.helper).foregroundStyle(StudioTheme.liveText).accessibilityIdentifier("studio-input-denied")
            }
        }
        .id(tick)
        .sheet(isPresented: $adding) { AddChannelSheet(model: model, host: host) { adding = false }.studioSheet() }
    }
}
