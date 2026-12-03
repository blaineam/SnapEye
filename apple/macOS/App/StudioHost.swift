import Foundation

/// The Studio engine (Rust, `crates/studio-host-ffi`) behind a small Swift face. Requests and replies are the JSON
/// wire format of `design/STUDIO-PROTOCOL.md`, the same the Windows and Linux app speaks.
final class StudioHost: @unchecked Sendable {
    private var handle: OpaquePointer?
    private let lock = NSLock()

    init(recordingsDirectory: URL?, keysFile: URL?) {
        handle = snapeye_studio_new(recordingsDirectory?.path, keysFile?.path)
    }
    deinit { snapeye_studio_free(handle) }

    /// One request. Returns the reply object, or nil when the request was not valid JSON.
    func dispatch(_ request: [String: Any]) -> [String: Any]? {
        guard let data = try? JSONSerialization.data(withJSONObject: request), let text = String(data: data, encoding: .utf8) else { return nil }
        return dispatch(json: text).flatMap { $0.data(using: .utf8) }.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }

    func dispatch(json: String) -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let p = snapeye_studio_dispatch(handle, json) else { return nil }
        defer { snapeye_studio_string_free(p) }
        return String(cString: p)
    }
}
