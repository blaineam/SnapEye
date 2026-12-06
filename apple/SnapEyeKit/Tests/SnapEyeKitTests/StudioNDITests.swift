import XCTest
@testable import SnapEyeKit

/// NDI is hidden wherever it cannot exist, and the destination presets read in the person's language.
final class StudioNDITests: XCTestCase {
    private func state(ndiAvailable: Bool?) throws -> StudioState {
        let ndi = ndiAvailable.map { "\"ndi\":{\"available\":\($0),\"on\":false,\"name\":\"SnapEye\",\"note\":\"\"}," } ?? ""
        let json = "{\"title\":\"t\",\"status\":\"\",\"live\":false,\"controls\":[],\"options\":[],\"items\":[{\"kind\":\"stream\",\"id\":\"stream\",\"live\":false,\"destinations\":[],\(ndi)\"notice\":\"\"}],\"preview\":null}"
        return try JSONDecoder().decode(StudioState.self, from: Data(json.utf8))
    }

    func testTheEngineSayingNoHidesNDIEverywhere() throws {
        XCTAssertFalse(try state(ndiAvailable: false).ndiShown)
    }

    func testNDIFollowsThePlatformWhenTheEngineAllowsIt() throws {
        XCTAssertEqual(try state(ndiAvailable: true).ndiShown, NDIPlatform.allowed)
        XCTAssertEqual(try state(ndiAvailable: nil).ndiShown, NDIPlatform.allowed)
        #if os(iOS)
        XCTAssertFalse(NDIPlatform.allowed, "iPhone and iPad never offer NDI")
        #endif
    }

    func testPresetTextsFollowTheLanguage() throws {
        let v = try JSONDecoder().decode(JSONValue.self, from: Data(#"{"en":"Copy the key","de":"Schlüssel kopieren","pt-BR":"Copie a chave","zh-Hans":"复制密钥"}"#.utf8))
        XCTAssertEqual(DestinationForm.localised(v, languages: ["de-DE"]), "Schlüssel kopieren")
        XCTAssertEqual(DestinationForm.localised(v, languages: ["pt_BR"]), "Copie a chave")
        XCTAssertEqual(DestinationForm.localised(v, languages: ["zh-Hans-CN"]), "复制密钥")
        XCTAssertEqual(DestinationForm.localised(v, languages: ["sv"]), "Copy the key")
    }
}
