import Foundation

/// What the Studio views watch. Every request goes to the engine off the main thread; the reply becomes the new
/// state, a refusal becomes a message in plain words and leaves the state as it was.
@MainActor
public final class StudioModel: ObservableObject {
    @Published public private(set) var state = StudioState.empty
    @Published public private(set) var message: String?
    @Published public private(set) var connected = false
    private let client: StudioClient
    private var poll: Task<Void, Never>?

    public init(transport: StudioTransport) { client = StudioClient(transport: transport) }

    public func refresh() async { let client = client; await run { try client.state() } }
    public func press(_ id: String, arg: Any? = nil) async {
        let client = client
        let arg = arg.map { UncheckedBox($0) }
        await run { try client.press(id, arg: arg?.value) }
    }
    public func set(_ id: String, _ value: Double) async { let client = client; await run { try client.set(option: id, value: value) } }
    public func set(_ id: String, _ value: String) async { let client = client; await run { try client.set(option: id, value: value) } }

    /// Keep the state fresh (meters, program and preview, the autopilot's position).
    public func startPolling(every interval: Duration = .milliseconds(400)) {
        poll?.cancel()
        poll = Task { [weak self] in
            while !Task.isCancelled {
                await self?.refresh()
                try? await Task.sleep(for: interval)
            }
        }
    }
    public func stopPolling() { poll?.cancel(); poll = nil }

    private struct UncheckedBox<T>: @unchecked Sendable { let value: T; init(_ v: T) { value = v } }

    private func run(_ work: @escaping @Sendable () throws -> StudioState) async {
        let result: Result<StudioState, Error> = await Task.detached { Result { try work() } }.value
        switch result {
        case .success(let s): state = s; message = nil; connected = true
        case .failure(let e): message = e.localizedDescription
        }
    }
}
