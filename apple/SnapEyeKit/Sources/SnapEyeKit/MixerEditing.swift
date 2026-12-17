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

/// Add a channel: pick the input device, which of its channels feed the new mixer channel, and a name.
struct AddChannelSheet: View {
    @ObservedObject var model: StudioModel
    var host: any StudioAudioInputHost
    var done: () -> Void
    @State private var name = ""
    @State private var device: String = ""
    @State private var picks: Set<Int> = [0]

    private var current: AudioInputDevice? { host.devices.first { $0.id == device } }

    var body: some View {
        VStack(alignment: .leading, spacing: StudioTheme.s15) {
            Text("Add a channel").font(StudioTheme.panelTitle).foregroundStyle(StudioTheme.text)
            TextField("Name (for example Host)", text: $name).studioField().accessibilityIdentifier("studio-addchannel-name")
            Picker("Input device", selection: $device) {
                ForEach(host.devices) { Text($0.available ? $0.name : trf("%@ (not connected)", $0.name)).tag($0.id) }
            }.accessibilityIdentifier("studio-addchannel-device")
            if let d = current, d.channels > 0 {
                Text("Channels from this device").studioHelper()
                HStack {
                    ForEach(0..<min(d.channels, 16), id: \.self) { c in
                        let on = picks.contains(c)
                        Button("\(c + 1)") { if !on { picks.insert(c) } else if picks.count > 1 { picks.remove(c) } }
                            .buttonStyle(StudioButtonStyle(.secondary, selected: on, height: 32)).accessibilityAddTraits(on ? .isSelected : [])
                            .accessibilityIdentifier("studio-addchannel-ch-\(c)")
                    }
                }
                Text(tr(picks.count > 1 ? "Several channels are mixed together into one." : "One channel, as a mono feed.")).studioHelper()
            }
            HStack {
                Button("Cancel") { done() }.buttonStyle(StudioButtonStyle(.quiet)).accessibilityIdentifier("studio-addchannel-cancel")
                Spacer()
                Button("Add") { add() }.buttonStyle(StudioButtonStyle(.primary))
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || device.isEmpty).accessibilityIdentifier("studio-addchannel-add")
            }
        }
        .padding(StudioTheme.s3).frame(minWidth: 320)
        .font(StudioTheme.body).foregroundStyle(StudioTheme.text).tint(StudioTheme.accent)
        .onAppear { device = host.selectedDeviceID ?? host.devices.first?.id ?? "" }
    }

    func add() {
        let id = AddChannelSheet.channelID(for: name, existing: Set(model.state.channels.map(\.itemID)))
        if host.selectedDeviceID != device { host.select(deviceID: device) }
        Task { await model.press("channel_add", arg: ["id": id, "name": name, "channels": 1, "input": ["device": device, "channels": picks.sorted().prefix(2).map { $0 + 1 }]]); done() }
    }

    /// A safe, unique channel id from a typed name.
    static func channelID(for name: String, existing: Set<String>) -> String {
        let base = String(name.lowercased().map { $0.isLetter || $0.isNumber ? $0 : "-" }).split(separator: "-").joined(separator: "-")
        let b = base.isEmpty ? "channel" : base
        if !existing.contains(b) { return b }
        var n = 2; while existing.contains("\(b)-\(n)") { n += 1 }
        return "\(b)-\(n)"
    }
}

/// The input-device status line under the mixer, and the Add channel button.
struct AudioInputsCard: View {
    @ObservedObject var model: StudioModel
    var host: any StudioAudioInputHost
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
                Button("Add channel") { adding = true }.buttonStyle(StudioButtonStyle(.secondary)).fixedSize().accessibilityIdentifier("studio-add-channel")
            }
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
