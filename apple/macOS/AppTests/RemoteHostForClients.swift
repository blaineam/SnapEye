import XCTest
import SnapEyeMacCore
@testable import SnapEye

/// Not a check of the Mac: it holds a paired Studio open for another app's Remote test (an iPhone simulator on this Mac reaches
/// it at 127.0.0.1). Loopback only, a fresh code each run, the sample studio, nothing of the owner's. Runs only when asked:
///   TEST_RUNNER_SNAPEYE_HOST_REMOTE=<seconds> TEST_RUNNER_SNAPEYE_HOST_LINK=<file> xcodebuild test -only-testing:SnapEyeAppTests/RemoteHostForClients
@MainActor
final class RemoteHostForClients: XCTestCase {
    func testHoldAPairedStudioForAnotherClient() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let seconds = env["SNAPEYE_HOST_REMOTE"].flatMap(Double.init), let linkFile = env["SNAPEYE_HOST_LINK"] else {
            throw XCTSkip("only when another client asks for a Mac to talk to")
        }
        let host = StudioHost(recordingsDirectory: nil, keysFile: nil)
        let loader = DemoStudioLoader(host: host, folder: DemoStudioLoaderTests.pack, defaults: UserDefaults(suiteName: "snapeye.remotehost.\(UUID().uuidString)")!)
        XCTAssertTrue(loader.load()); defer { loader.stop() }
        let token = RemoteRouter.newToken()
        let server = RemoteServer(router: RemoteRouter(token: token, controller: RemoteBridge(model: nil, studioHost: { host })))
        try await server.start(port: 0, loopbackOnly: true)
        defer { server.stop() }
        try RemoteRouter.pairingURL(host: "127.0.0.1", port: server.port, token: token).write(toFile: linkFile, atomically: true, encoding: .utf8)
        try await Task.sleep(for: .seconds(min(seconds, 900)))
        try? FileManager.default.removeItem(atPath: linkFile)
    }
}
