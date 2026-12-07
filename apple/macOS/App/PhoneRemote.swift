import Foundation
import SystemConfiguration

/// What the app answers a paired phone with. The Rust server (`snapeye_remote_*`) does everything else: TLS, pairing,
/// the list of phones, the limits, which requests a phone may make and what is cut out of the replies.
protocol RemoteController: AnyObject, Sendable {
    func state() -> [String: Any]
    func press(_ id: String) -> String?   // nil = ok, otherwise the error text
    /// One Studio request of the wire format (design/STUDIO-PROTOCOL.md), answered by the engine when Studio is open.
    func studio(_ request: [String: Any]) -> [String: Any]
}

/// The handler's `user` pointer. A server thread may still be answering after the remote stops, so the reference is
/// dropped only when the server calls `remoteRelease`.
private final class RemoteAnswers {
    let controller: RemoteController
    init(_ controller: RemoteController) { self.controller = controller }

    func answer(_ what: String, _ body: [String: Any]) -> [String: Any] {
        switch what {
        case "state": return controller.state()
        case "press": return controller.press(body["id"] as? String ?? "").map { ["ok": false, "error": $0] } ?? ["ok": true]
        case "studio": return controller.studio(body)
        default: return ["ok": false, "error": "unknown request"]
        }
    }
}

private func remoteHandler(user: UnsafeMutableRawPointer?, what: UnsafePointer<CChar>?, body: UnsafePointer<CChar>?, replyTo: UnsafeMutableRawPointer?) {
    guard let user, let what, let body else { return }
    let answers = Unmanaged<RemoteAnswers>.fromOpaque(user).takeUnretainedValue()
    let request = (try? JSONSerialization.jsonObject(with: Data(String(cString: body).utf8)) as? [String: Any]) ?? [:]
    let reply = answers.answer(String(cString: what), request)
    if let data = try? JSONSerialization.data(withJSONObject: reply), let text = String(data: data, encoding: .utf8) {
        snapeye_remote_reply(replyTo, text)
    }
}

/// May run inside `snapeye_remote_stop` or later on a server thread: it only drops the reference.
private func remoteRelease(user: UnsafeMutableRawPointer?) {
    if let user { Unmanaged<RemoteAnswers>.fromOpaque(user).release() }
}

struct PairingProblem: LocalizedError, Equatable {
    var message: String
    var errorDescription: String? { message }
}

/// A running remote. Releasing it stops the server and cuts every phone's connection.
final class PhoneRemote: PhonePairingServer {
    private let handle: OpaquePointer

    /// Where the list of phones is kept (and the key, only when there is no keychain).
    static var configDirectory: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("SnapEye", isDirectory: true)
    }

    init(controller: RemoteController, port: UInt16, directory: URL = PhoneRemote.configDirectory) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let user = Unmanaged.passRetained(RemoteAnswers(controller)).toOpaque()
        let name = Host.current().localizedName ?? "SnapEye"
        let local = SCDynamicStoreCopyLocalHostName(nil) as String?
        guard let h = snapeye_remote_start(directory.path, name, local, port, remoteHandler, remoteRelease, user) else {   // released for us
            throw PairingProblem(message: Self.lastError())
        }
        handle = h
    }

    deinit { snapeye_remote_stop(handle) }

    /// Removes a saved key and phone list that can no longer be read.
    static func forget(directory: URL = PhoneRemote.configDirectory) { _ = snapeye_remote_forget(directory.path) }

    private static func lastError() -> String { taken(snapeye_remote_last_error()) ?? "" }

    private static func taken(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { snapeye_studio_string_free(p) }
        return String(cString: p)
    }

    private static func json(_ p: UnsafeMutablePointer<CChar>?) -> Any? {
        taken(p).flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8), options: .fragmentsAllowed) }
    }

    func newCode() throws -> PairingCode {
        let o = Self.json(snapeye_remote_pair_code(handle)) as? [String: Any]
        guard let link = o?["link"] as? String else { throw PairingProblem(message: o?["error"] as? String ?? "") }
        return PairingCode(link: link, expiresIn: o?["expires_in"] as? Int ?? 120)
    }

    func cancelCode() { snapeye_remote_cancel_code(handle) }

    func pending() -> PendingPhone? {
        guard let o = Self.json(snapeye_remote_pending(handle)) as? [String: Any], let name = o["name"] as? String, let number = o["number"] as? String else { return nil }
        return PendingPhone(name: name, number: number)
    }

    func answer(_ number: String, allow: Bool) { snapeye_remote_answer(handle, number, allow ? 1 : 0) }
    func reused() -> Bool { snapeye_remote_reused(handle) == 1 }

    func devices() -> [PairedPhone] {
        let date: (Any?) -> Date? = { ($0 as? NSNumber).flatMap { $0.doubleValue > 0 ? Date(timeIntervalSince1970: $0.doubleValue) : nil } }
        return (Self.json(snapeye_remote_devices(handle)) as? [[String: Any]] ?? []).compactMap { d in
            guard let id = d["id"] as? String else { return nil }
            return PairedPhone(id: id, name: d["name"] as? String ?? "", pairedAt: date(d["paired_at"]), lastUsed: date(d["last_used"]))
        }
    }

    /// A removal that could not be saved would come back after a restart, so it is an error to show.
    private func check(_ ok: Int32) throws {
        if ok == 0 { throw PairingProblem(message: Self.lastError()) }
    }
    func revoke(_ id: String) throws { try check(snapeye_remote_revoke(handle, id)) }
    func removeAll() throws { try check(snapeye_remote_remove_all(handle)) }
    func reset() throws { try check(snapeye_remote_reset(handle)) }
}
