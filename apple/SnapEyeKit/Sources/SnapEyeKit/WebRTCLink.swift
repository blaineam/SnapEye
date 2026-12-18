import Foundation

/// What the phone-camera screen needs from a WebRTC stack. The app implements this with the
/// WebRTC binary package; tests and the UI-test mode use `FakeCameraLink`.
public protocol CameraLink: AnyObject, Sendable {
    /// Start capture, apply the offer, gather candidates, return the answer.
    func answer(offer: SessionDescription, front: Bool, microphone: Bool) async throws -> SessionDescription
    func switchCamera() async
    func setMicrophone(enabled: Bool)
    func close()
    var stateUpdates: AsyncStream<LinkState> { get }
}

public enum LinkState: String, Sendable { case idle, connecting, connected, reconnecting, failed }

/// Phone-camera session: decodes the link/code, drives a `CameraLink`, produces the answer code.
@MainActor
public final class CameraSession: ObservableObject {
    @Published public private(set) var state: LinkState = .idle
    @Published public private(set) var answerCode: String?
    @Published public private(set) var error: String?
    @Published public var front = false
    @Published public var microphone = true

    private let link: CameraLink
    private var watcher: Task<Void, Never>?

    public init(link: CameraLink) { self.link = link }

    public func start(offerInput: String) async {
        error = nil; answerCode = nil
        let code = PhoneCode.offerCode(fromLink: offerInput) ?? offerInput
        do {
            let offer = try PhoneCode.decode(code)
            guard offer.type == .offer else {
                error = tr("That is a phone's answer. Paste the link SnapEye shows on the computer.")
                return
            }
            state = .connecting
            watcher?.cancel()
            let updates = link.stateUpdates
            watcher = Task { [weak self] in
                for await s in updates { self?.state = s }
            }
            let ans = try await link.answer(offer: offer, front: front, microphone: microphone)
            answerCode = try PhoneCode.encode(ans)
        } catch {
            state = .failed
            self.error = error.localizedDescription
        }
    }

    public func stop() {
        watcher?.cancel()
        link.close()
        state = .idle; answerCode = nil
    }
}

/// Deterministic stand-in for tests and UI tests.
public final class FakeCameraLink: CameraLink, @unchecked Sendable {
    public var failWith: Error?
    public private(set) var closed = false
    /// When the pretend computer connects after the answer: `.zero` at once (the kit's tests), `nil` never (the answer stays on
    /// screen for the UI tests), or after that long (`-SNAPEYE_CAMERA_CONNECT_AFTER`).
    public let connectAfter: Duration?
    private let continuation: AsyncStream<LinkState>.Continuation
    public let stateUpdates: AsyncStream<LinkState>
    public init(connectAfter: Duration? = .zero) {
        self.connectAfter = connectAfter
        var c: AsyncStream<LinkState>.Continuation!
        stateUpdates = AsyncStream { c = $0 }
        continuation = c
    }
    public func answer(offer: SessionDescription, front: Bool, microphone: Bool) async throws -> SessionDescription {
        if let failWith { throw failWith }
        if let connectAfter {
            if connectAfter == .zero { continuation.yield(.connected) }
            else {
                Task { [self] in
                    try? await Task.sleep(for: connectAfter)
                    if !closed { continuation.yield(.connected) }
                }
            }
        }
        return SessionDescription(type: .answer, sdp: "v=0\r\ns=fake\r\n")
    }
    public func switchCamera() async {}
    public func setMicrophone(enabled: Bool) {}
    public func close() { closed = true; continuation.yield(.idle) }
}
