import XCTest
@testable import SnapEyeKit

final class AudioInputsTests: XCTestCase {
    func testMonoFeedPicksOneChannel() {
        // two frames of a 4-channel interface: ch0 = 1, ch1 = 2, ch2 = 3, ch3 = 4
        let x: [Float] = [1, 2, 3, 4, 1, 2, 3, 4]
        let out = AudioChannelMapper.mix(interleaved: x, channels: 4, bindings: [.init(mixerID: "host", deviceChannels: [0]), .init(mixerID: "guest", deviceChannels: [2])])
        XCTAssertEqual(out["host"], [1, 1]); XCTAssertEqual(out["guest"], [3, 3])
    }
    func testTwoChannelsAreSummedToMono() {
        let out = AudioChannelMapper.mix(interleaved: [1, 3, 1, 3], channels: 2, bindings: [.init(mixerID: "pair", deviceChannels: [0, 1])])
        XCTAssertEqual(out["pair"], [2, 2])
    }
    func testOutOfRangeChannelsAreIgnoredAndEmptyBindingsDropped() {
        let out = AudioChannelMapper.mix(interleaved: [1, 2], channels: 2, bindings: [.init(mixerID: "a", deviceChannels: [5]), .init(mixerID: "b", deviceChannels: [1, 9])])
        XCTAssertNil(out["a"]); XCTAssertEqual(out["b"], [2])
    }
    func testResampleKeepsDuration() {
        let x = [Float](repeating: 0.5, count: 44_100)
        let y = AudioChannelMapper.resampleTo48k(x, from: 44_100)
        XCTAssertEqual(y.count, 48_000, accuracy: 2)
        XCTAssertEqual(AudioChannelMapper.resampleTo48k(x, from: 48_000).count, x.count)
    }
    func testBindingsRoundTrip() throws {
        let b = [AudioChannelBinding(mixerID: "mic1", deviceChannels: [0, 1])]
        XCTAssertEqual(try JSONDecoder().decode([AudioChannelBinding].self, from: JSONEncoder().encode(b)), b)
    }

    func testChannelIDsAreSafeAndUnique() {
        XCTAssertEqual(AddChannelSheet.channelID(for: "Host mic!", existing: []), "host-mic")
        XCTAssertEqual(AddChannelSheet.channelID(for: "Host mic", existing: ["host-mic"]), "host-mic-2")
        XCTAssertEqual(AddChannelSheet.channelID(for: "!!!", existing: []), "channel")
    }

    /// The engine takes a channel id of 1 to 32 of a-z, 0-9, - and _ (studio-audio-rt `valid_id`). Input names come from the
    /// system in the person's language and can be long, so every one of them must still make an id the engine takes.
    func testEveryInputNameMakesAnIdTheEngineTakes() {
        func valid(_ id: String) -> Bool {
            !id.isEmpty && id.count <= 32 && id.unicodeScalars.allSatisfy { ("a"..."z").contains($0) || ("0"..."9").contains($0) || $0 == "-" || $0 == "_" }
        }
        let names = ["USB Interface, Eingänge 1 und 2", "USB Interface, entrée 3", "iPhoneのマイク", "Micrófono del iPhone", "아이폰 마이크",
                     "iPhone 麦克风", "Straße Mikrofon", "🎙️", String(repeating: "A", count: 40), "USB Audio Interface With A Very Long Name, input 12"]
        for name in names {
            let id = AddChannelSheet.channelID(for: name, existing: [])
            XCTAssertTrue(valid(id), "\(name) -> \(id)")
            // and the second one from the same name, with its number, still fits
            let again = AddChannelSheet.channelID(for: name, existing: [id])
            XCTAssertTrue(valid(again), "\(name) again -> \(again)")
            XCTAssertNotEqual(again, id)
        }
        XCTAssertEqual(AddChannelSheet.channelID(for: "Micrófono del iPhone", existing: []), "microfono-del-iphone")
        XCTAssertEqual(AddChannelSheet.channelID(for: "USB Interface, entrée 3", existing: []), "usb-interface-entree-3")
        XCTAssertEqual(AddChannelSheet.channelID(for: String(repeating: "a", count: 40), existing: [String(repeating: "a", count: 32)]),
                       String(repeating: "a", count: 30) + "-2")
        // every localised pattern of a numbered input, filled in as the sheet does
        for (i, n) in ["Mikrofon, Eingang 1", "Micro, entrée 2", "Micrófono, entrada 3", "マイク、入力 4", "마이크, 입력 5", "麦克风，输入 6"].enumerated() {
            XCTAssertTrue(valid(AddChannelSheet.channelID(for: n, existing: [])), "pattern \(i): \(n)")
        }
    }

    /// Adding a channel asks for nothing: each connected input is one choice, and the channel takes the input's own name.
    @MainActor func testAChannelIsNamedAfterItsInputWithNothingTyped() async {
        let devices = [AudioInputDevice(id: "builtin", name: "iPhone Microphone", channels: 1),
                       AudioInputDevice(id: "usb", name: "USB Interface", channels: 4),
                       AudioInputDevice(id: "pair", name: "Stereo Recorder", channels: 2),
                       AudioInputDevice(id: "gone", name: "Saved input", channels: 0, available: false),
                       AudioInputDevice(id: "unplugged", name: "Headset", channels: 1, available: false)]
        let c = AddChannelSheet.choices(devices)
        XCTAssertEqual(c.map(\.name), ["iPhone Microphone",
                                       "USB Interface, input 1", "USB Interface, input 2", "USB Interface, input 3", "USB Interface, input 4",
                                       "USB Interface, inputs 1 and 2", "USB Interface, inputs 3 and 4",
                                       "Stereo Recorder, input 1", "Stereo Recorder, input 2", "Stereo Recorder, inputs 1 and 2"],
                       "an input that is not connected is not offered")
        XCTAssertEqual(c[0].channels, [0]); XCTAssertEqual(c[3].channels, [2]); XCTAssertEqual(c[6].channels, [2, 3])
        XCTAssertEqual(Set(c.map(\.id)).count, c.count, "every choice is its own")
        // what the engine is asked: the input's name, an id made from it, the device and its channels counted from 1
        let first = AddChannelSheet.request(c[0], channels: [])
        XCTAssertEqual(first["name"] as? String, "iPhone Microphone"); XCTAssertEqual(first["id"] as? String, "iphone-microphone")
        XCTAssertEqual((first["input"] as? [String: Any])?["device"] as? String, "builtin")
        XCTAssertEqual((first["input"] as? [String: Any])?["channels"] as? [Int], [1])
        XCTAssertEqual((AddChannelSheet.request(c[6], channels: [])["input"] as? [String: Any])?["channels"] as? [Int], [3, 4])
        // a second channel from the same input is told apart by a number
        XCTAssertEqual(AddChannelSheet.channelName("iPhone Microphone", existing: []), "iPhone Microphone")
        XCTAssertEqual(AddChannelSheet.channelName("iPhone Microphone", existing: ["iPhone Microphone"]), "iPhone Microphone 2")
        XCTAssertEqual(AddChannelSheet.channelName("iPhone Microphone", existing: ["iPhone Microphone", "iPhone Microphone 2"]), "iPhone Microphone 3")
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let taken = try! XCTUnwrap(model.state.channels.first)
        let again = AddChannelSheet.request(.init(device: "builtin", channels: [0], name: taken.name), channels: model.state.channels)
        XCTAssertEqual(again["name"] as? String, taken.name + " 2")
        XCTAssertFalse(model.state.channels.map(\.itemID).contains(again["id"] as? String ?? ""), "and its id is new")
        // the engine takes names of up to 40 characters: a long device name is shortened, never refused
        let long = String(repeating: "A", count: 60)
        XCTAssertEqual(AddChannelSheet.choices([AudioInputDevice(id: "x", name: long, channels: 1)])[0].name.count, 40)
        XCTAssertLessThanOrEqual(AddChannelSheet.name(long, inputs: [0, 1]).count, 40)
        XCTAssertTrue(AddChannelSheet.name(long, inputs: [0, 1]).hasSuffix(", inputs 1 and 2"))
        let full = String(repeating: "B", count: 40)
        let numbered = AddChannelSheet.channelName(full, existing: [full])
        XCTAssertEqual(numbered.count, 40); XCTAssertTrue(numbered.hasSuffix(" 2"))
        XCTAssertEqual(AddChannelSheet.choices([AudioInputDevice(id: "x", name: "  ", channels: 1)])[0].name, "Input", "a device with no name still gets one")
    }

    func testPanWording() {
        XCTAssertEqual(ChannelEditor.panText(0), "Centre"); XCTAssertEqual(ChannelEditor.panText(-20), "L 20"); XCTAssertEqual(ChannelEditor.panText(35), "R 35")
    }

    @MainActor func testEngineFieldsTheEditorReadsAreParsed() async {
        let model = StudioModel(transport: StudioDemoTransport())
        await model.refresh()
        let mic1 = try! XCTUnwrap(model.state.channels.first { $0.itemID == "mic1" })
        XCTAssertEqual(mic1.raw["slots"]?.array?.count, 2)
        XCTAssertEqual(mic1.raw["slots"]?.array?.last?["bypass"]?.bool, true)
        XCTAssertNotNil(model.state.option("pan:mic1")); XCTAssertNotNil(model.state.option("monitor:mic1"))
        XCTAssertEqual(model.state.items("plugin_catalog").first?.raw["plugins"]?.array?.first?["id"]?.string, "au:warm-eq")
        XCTAssertEqual(model.state.channels.first { $0.itemID == "mic2" }?.raw["device_state"]?.string, "missing")
    }
}

final class RefusalWordsTests: XCTestCase {
    func testEveryLayoutCodeHasPlainWordsAndNoEngineSentence() {
        for c in ["unknown_scene", "unknown_layout", "unknown_source", "layout_no_slots", "layout_nothing_to_show", "bad_slots"] {
            let w = StudioRefusal.words(code: c)
            XCTAssertNotNil(w, c); XCTAssertFalse(w!.contains("_"), "no code names in the words: \(w!)")
        }
        XCTAssertNil(StudioRefusal.words(code: nil)); XCTAssertNil(StudioRefusal.words(code: "something_new"))
    }
    func testARefusalWithACodeShowsTheWordsNotTheEngineText() throws {
        final class T: StudioTransport { func send(_ r: String) -> String? { #"{"ok":false,"error":"scene 'x' has no slots filled in","code":"layout_no_slots"}"# } }
        XCTAssertThrowsError(try StudioClient(transport: T()).press("layout:pip-br")) { e in
            XCTAssertEqual((e as? StudioError)?.message, StudioRefusal.words(code: "layout_no_slots"))
        }
    }
}

final class CleanupSwitchTests: XCTestCase {
    func item(bypass: Bool, on: Bool) throws -> StudioItem {
        let features = ["noise", "level", "tone"].map { "\"\($0)\":{\"on\":\(on)}" }.joined(separator: ",")
        let json = "{\"kind\":\"cleanup\",\"channel\":\"a\",\"bypass\":\(bypass),\"features\":{\(features)}}"
        return try JSONDecoder().decode(StudioItem.self, from: Data(json.utf8))
    }
    func testOnMeansNotBypassedAndSomethingWorking() throws {
        XCTAssertTrue(CleanupSwitch.isOn(try item(bypass: false, on: true)))
        XCTAssertFalse(CleanupSwitch.isOn(try item(bypass: true, on: true)), "bypassed is off, whatever is set")
        XCTAssertFalse(CleanupSwitch.isOn(try item(bypass: false, on: false)), "nothing set to work is off")
    }
    func testSwitchingKeepsSettingsAndTurnsSomethingOnWhenNothingWas() throws {
        XCTAssertEqual(CleanupSwitch.presses(on: false, channel: "a", cleanup: try item(bypass: false, on: true)).map(\.id), ["cleanup_bypass"])
        XCTAssertEqual(CleanupSwitch.presses(on: true, channel: "a", cleanup: try item(bypass: true, on: true)).map(\.id), ["cleanup_bypass"])
        XCTAssertEqual(CleanupSwitch.presses(on: true, channel: "a", cleanup: try item(bypass: false, on: false)).map(\.id), ["cleanup_bypass", "cleanup_feature", "cleanup_feature", "cleanup_feature"])
    }

    func testOnlyADeviceComingOrGoingRestartsTheCapture() {
        XCTAssertTrue(AudioRouteChange.needsRestart(reasonRaw: 1))   // new device
        XCTAssertTrue(AudioRouteChange.needsRestart(reasonRaw: 2))   // old device gone
        XCTAssertTrue(AudioRouteChange.needsRestart(reasonRaw: 0))   // unknown
        XCTAssertTrue(AudioRouteChange.needsRestart(reasonRaw: nil))
        for own in [3, 4, 6, 7, 8] as [UInt] { XCTAssertFalse(AudioRouteChange.needsRestart(reasonRaw: own), "reason \(own) is what starting the capture does itself") }
    }
}
