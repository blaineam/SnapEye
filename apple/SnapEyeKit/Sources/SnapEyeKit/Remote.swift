import Foundation
import Security
import CryptoKit

/// One button on the computer's phone remote (`GET /api/state` → `controls`).
public struct RemoteControl: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var label: String
    public var active: Bool
    public var primary: Bool
    public init(id: String, label: String, active: Bool = false, primary: Bool = false) {
        self.id = id; self.label = label; self.active = active; self.primary = primary
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decode(String.self, forKey: .label)
        active = try c.decodeIfPresent(Bool.self, forKey: .active) ?? false
        primary = try c.decodeIfPresent(Bool.self, forKey: .primary) ?? false
    }
}

public struct RemoteState: Codable, Equatable, Sendable {
    public var title: String
    public var status: String
    public var live: Bool
    public var controls: [RemoteControl]
    public init(title: String, status: String, live: Bool = false, controls: [RemoteControl] = []) {
        self.title = title; self.status = status; self.live = live; self.controls = controls
    }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? "SnapEye"
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? ""
        live = try c.decodeIfPresent(Bool.self, forKey: .live) ?? false
        controls = try c.decodeIfPresent([RemoteControl].self, forKey: .controls) ?? []
    }
}

public enum RemoteError: Error, Equatable, LocalizedError {
    case badLink
    /// A link from before the secure remote (`http://…/?t=`).
    case oldLink
    /// The pairing code was wrong, already used or older than two minutes.
    case expired
    case anotherPhoneWaiting
    case slowDown
    case denied
    /// The server's key is not the one in the pairing code.
    case wrongComputer
    /// The computer no longer knows this phone (removed or reset there).
    case unauthorized
    case rejected(String)
    case network(String)
    public var errorDescription: String? {
        switch self {
        case .badLink: return tr("That isn't a SnapEye remote link.")
        case .oldLink: return tr("Update SnapEye on the computer and scan the new code.")
        case .expired: return tr("That code has expired. Show a new one on the computer.")
        case .anotherPhoneWaiting: return tr("Another phone is waiting on the computer. Answer it there, then try again.")
        case .slowDown: return tr("Too many tries. Wait a moment, then try again.")
        case .denied: return tr("The computer did not allow this phone.")
        case .wrongComputer: return tr("This is not the computer you paired with. Scan its code again.")
        case .unauthorized: return tr("This phone was removed on the computer. Pair it again.")
        case .rejected(let m): return m
        case .network(let m): return trf("Can't reach the computer: %@", m)
        }
    }
}

/// What the computer's QR code holds: `snapeye://pair?v=2&h=<address>[&h=…]&p=<port>&k=<pin>&c=<code>`.
public struct RemoteInvite: Equatable, Sendable {
    public var hosts: [String]
    public var port: Int
    /// base64url (no padding) of SHA-256 over the server key's SubjectPublicKeyInfo.
    public var pin: String
    /// Single use, two minutes.
    public var code: String

    public init(link: String) throws {
        let t = link.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let u = URLComponents(string: t), let scheme = u.scheme?.lowercased() else { throw RemoteError.badLink }
        let items = u.queryItems ?? []
        func value(_ n: String) -> String? { items.first { $0.name == n }?.value }
        if ["http", "https"].contains(scheme), value("t") != nil { throw RemoteError.oldLink }
        guard scheme == "snapeye", u.host == "pair" else { throw RemoteError.badLink }
        guard value("v") == "2" else { throw RemoteError.oldLink }
        let hosts = items.filter { $0.name == "h" }.compactMap(\.value).filter { !$0.isEmpty }
        guard !hosts.isEmpty, let port = value("p").flatMap(Int.init), (1...65535).contains(port),
              let pin = value("k"), !pin.isEmpty, let code = value("c"), code.count == 32, code.allSatisfy(\.isHexDigit)
        else { throw RemoteError.badLink }
        self.hosts = hosts; self.port = port; self.pin = pin; self.code = code
    }
}

/// A computer this phone is paired with. The secret is a credential: keep it in the Keychain, this device only.
public struct RemotePairing: Equatable, Codable, Sendable {
    public var hosts: [String]
    public var port: Int
    public var pin: String
    public var device: String
    public var secret: String
    public var computer: String
    public init(hosts: [String], port: Int, pin: String, device: String, secret: String, computer: String = "") {
        self.hosts = hosts; self.port = port; self.pin = pin; self.device = device; self.secret = secret; self.computer = computer
    }
    var authorization: String { "SnapEye \(device).\(secret)" }
}

/// The server's identity is its key: nothing but a leaf whose public key hashes to the pin is accepted.
public enum RemotePin {
    /// The DER that turns Apple's raw P-256 point into a SubjectPublicKeyInfo.
    static let p256Header: [UInt8] = [0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
                                      0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00]
    public static func pin(rawP256 point: Data) -> String {
        let digest = Data(SHA256.hash(data: Data(p256Header) + point))
        return digest.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
    static func matches(_ trust: SecTrust, pin: String) -> Bool {
        guard let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first, let key = SecCertificateCopyKey(leaf),
              let raw = SecKeyCopyExternalRepresentation(key, nil) as Data?, raw.count == 65 else { return false }
        return Self.pin(rawP256: raw) == pin
    }
}

/// TLS 1.3 to the pinned key only, no redirects. Name, dates and chain are ignored: the pin is the whole identity.
final class PinnedDelegate: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    let pin: String
    private let lock = NSLock()
    private var refused = false
    var mismatched: Bool { lock.lock(); defer { lock.unlock() }; return refused }
    init(pin: String) { self.pin = pin }
    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust, let trust = challenge.protectionSpace.serverTrust else {
            return completionHandler(.performDefaultHandling, nil)
        }
        if RemotePin.matches(trust, pin: pin) { completionHandler(.useCredential, URLCredential(trust: trust)) }
        else { lock.lock(); refused = true; lock.unlock(); completionHandler(.cancelAuthenticationChallenge, nil) }
    }
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

/// One pinned connection to one computer, trying each address it gave in turn. `protocols` lets tests stand in a fake server.
public final class RemoteLink: @unchecked Sendable {
    public let hosts: [String]
    public let port: Int
    private let delegate: PinnedDelegate
    private let session: URLSession
    private let lock = NSLock()
    private var preferred = 0

    public init(hosts: [String], port: Int, pin: String, protocols: [AnyClass]? = nil) {
        self.hosts = hosts; self.port = port
        let config = URLSessionConfiguration.ephemeral
        config.tlsMinimumSupportedProtocolVersion = .TLSv13
        config.httpShouldSetCookies = false
        config.urlCache = nil
        if let protocols { config.protocolClasses = protocols }
        delegate = PinnedDelegate(pin: pin)
        session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
    }
    deinit { session.finishTasksAndInvalidate() }

    private func url(_ host: String, _ path: String) -> URL? {
        let h = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host   // IPv6
        return URL(string: "https://\(h):\(port)/\(path)")
    }

    /// Blocking; call off the main thread. Throws only when no address answered, or the key was wrong.
    public func perform(_ path: String, method: String = "GET", authorization: String? = nil, body: Data? = nil, timeout: TimeInterval = 6) throws -> (Data, Int) {
        lock.lock(); let start = preferred; lock.unlock()
        var last = tr("no address answered")
        for i in 0..<hosts.count {
            let index = (start + i) % hosts.count
            guard let u = url(hosts[index], path) else { continue }
            var r = URLRequest(url: u, timeoutInterval: timeout)
            r.httpMethod = method
            if let authorization { r.setValue(authorization, forHTTPHeaderField: "Authorization") }
            if let body { r.httpBody = body; r.setValue("application/json", forHTTPHeaderField: "Content-Type") }
            r.httpShouldHandleCookies = false
            let box = Box(), done = DispatchSemaphore(value: 0)
            session.dataTask(with: r) { data, response, error in
                if let code = (response as? HTTPURLResponse)?.statusCode { box.reply = (data ?? Data(), code) } else { box.error = error?.localizedDescription }
                done.signal()
            }.resume()
            done.wait()
            if let reply = box.reply { lock.lock(); preferred = index; lock.unlock(); return reply }
            if delegate.mismatched { throw RemoteError.wrongComputer }
            last = box.error ?? last
        }
        throw RemoteError.network(last)
    }

    private final class Box: @unchecked Sendable { var reply: (Data, Int)?; var error: String? }
}

/// Pairing: ask with the code, show the number the computer shows, wait for Allow.
public struct RemotePairer: Sendable {
    public let invite: RemoteInvite
    private let link: RemoteLink
    public init(invite: RemoteInvite, protocols: [AnyClass]? = nil) {
        self.invite = invite
        link = RemoteLink(hosts: invite.hosts, port: invite.port, pin: invite.pin, protocols: protocols)
    }

    public struct Waiting: Equatable, Sendable { public var ticket: String; public var number: String }
    public enum Answer: Equatable, Sendable { case pending, denied, allowed(RemotePairing) }

    public func ask(name: String) throws -> Waiting {
        let body = try JSONSerialization.data(withJSONObject: ["code": invite.code, "name": String(name.prefix(40))])
        let (d, code) = try link.perform("pair", method: "POST", body: body)
        switch code {
        case 200:
            guard let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any], let ticket = o["ticket"] as? String, let number = o["number"] as? String else { throw RemoteError.rejected(trf("Unexpected answer (%lld).", code)) }
            return Waiting(ticket: ticket, number: number)
        case 401: throw RemoteError.expired
        case 409: throw RemoteError.anotherPhoneWaiting
        case 429: throw RemoteError.slowDown
        default: throw RemoteError.rejected(trf("Unexpected answer (%lld).", code))
        }
    }

    public func answer(_ ticket: String) throws -> Answer {
        let (d, code) = try link.perform("pair/" + ticket)
        if code == 401 { throw RemoteError.expired }
        if code == 429 { return .pending }
        guard code == 200, let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any], let status = o["status"] as? String else { throw RemoteError.rejected(trf("Unexpected answer (%lld).", code)) }
        switch status {
        case "pending": return .pending
        case "denied": return .denied
        case "allowed":
            guard let device = o["device"] as? String, let secret = o["secret"] as? String else { throw RemoteError.rejected(trf("Unexpected answer (%lld).", code)) }
            return .allowed(RemotePairing(hosts: invite.hosts, port: invite.port, pin: invite.pin, device: device, secret: secret, computer: o["computer"] as? String ?? ""))
        default: throw RemoteError.rejected(trf("Unexpected answer (%lld).", code))
        }
    }
}

/// Talks to a paired computer.
public struct RemoteClient: Sendable {
    public let pairing: RemotePairing
    private let link: RemoteLink

    public init(pairing: RemotePairing, protocols: [AnyClass]? = nil) {
        self.pairing = pairing
        link = RemoteLink(hosts: pairing.hosts, port: pairing.port, pin: pairing.pin, protocols: protocols)
    }

    private func send(_ path: String, method: String = "GET", body: Data? = nil) async throws -> (Data, Int) {
        let link = link, auth = pairing.authorization
        return try await Task.detached { try link.perform(path, method: method, authorization: auth, body: body) }.value
    }

    public func state() async throws -> RemoteState {
        let (d, code) = try await send("api/state")
        if code == 401 { throw RemoteError.unauthorized }
        if code == 429 { throw RemoteError.slowDown }
        guard code == 200, let s = try? JSONDecoder().decode(RemoteState.self, from: d) else {
            throw RemoteError.rejected(trf("Unexpected answer (%lld).", code))
        }
        return s
    }

    public func press(_ id: String) async throws {
        let body = try JSONSerialization.data(withJSONObject: ["id": id])
        let (d, code) = try await send("api/press", method: "POST", body: body)
        switch code {
        case 200: return
        case 401: throw RemoteError.unauthorized
        case 429: throw RemoteError.slowDown
        case 422:
            let msg = (try? JSONSerialization.jsonObject(with: d) as? [String: Any])?["error"] as? String
            throw RemoteError.rejected(msg ?? tr("The computer refused that button."))
        default: throw RemoteError.rejected(trf("Unexpected answer (%lld).", code))
        }
    }

    /// "Forget this computer": it removes this phone. Erase the local credential whether or not it answers.
    public func forget() async { _ = try? await send("api/device", method: "DELETE") }
}
