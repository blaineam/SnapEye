import Foundation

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
    case unauthorized
    case rejected(String)
    case network(String)
    public var errorDescription: String? {
        switch self {
        case .badLink: return tr("That isn't a SnapEye remote link.")
        case .unauthorized: return tr("The computer didn't accept this pairing. Scan the code again.")
        case .rejected(let m): return m
        case .network(let m): return trf("Can't reach the computer: %@", m)
        }
    }
}

/// A pairing link from the Windows app: `http://<host>:<port>/?t=<token>`.
public struct RemotePairing: Equatable, Codable, Sendable {
    public var base: URL
    public var token: String

    public init(base: URL, token: String) { self.base = base; self.token = token }

    public init(link: String) throws {
        let t = link.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let u = URLComponents(string: t), let scheme = u.scheme, ["http", "https"].contains(scheme),
              u.host != nil,
              let token = u.queryItems?.first(where: { $0.name == "t" })?.value, !token.isEmpty
        else { throw RemoteError.badLink }
        var b = u
        b.query = nil; b.path = "/"; b.fragment = nil
        guard let base = b.url else { throw RemoteError.badLink }
        self.base = base; self.token = token
    }
}

/// Talks to `snapeye-remote`. The transport is a URLSession so tests can swap in a fake server.
public struct RemoteClient: Sendable {
    public let pairing: RemotePairing
    private let session: URLSession

    public init(pairing: RemotePairing, session: URLSession = .shared) {
        self.pairing = pairing; self.session = session
    }

    private func request(_ path: String, method: String = "GET", body: Data? = nil) -> URLRequest {
        var r = URLRequest(url: pairing.base.appendingPathComponent(path), timeoutInterval: 6)
        r.httpMethod = method
        r.setValue("snapeye_remote=\(pairing.token)", forHTTPHeaderField: "Cookie")
        r.httpShouldHandleCookies = false
        if let body {
            r.httpBody = body
            r.setValue("application/json", forHTTPHeaderField: "Content-Type")
            r.setValue("1", forHTTPHeaderField: "X-SnapEye")
        }
        return r
    }

    private func send(_ r: URLRequest) async throws -> (Data, Int) {
        do {
            let (d, resp) = try await session.data(for: r)
            return (d, (resp as? HTTPURLResponse)?.statusCode ?? 0)
        } catch { throw RemoteError.network(error.localizedDescription) }
    }

    public func state() async throws -> RemoteState {
        let (d, code) = try await send(request("api/state"))
        if code == 401 { throw RemoteError.unauthorized }
        guard code == 200, let s = try? JSONDecoder().decode(RemoteState.self, from: d) else {
            throw RemoteError.rejected(trf("Unexpected answer (%lld).", code))
        }
        return s
    }

    public func press(_ id: String) async throws {
        let body = try JSONSerialization.data(withJSONObject: ["id": id])
        let (d, code) = try await send(request("api/press", method: "POST", body: body))
        switch code {
        case 200: return
        case 401: throw RemoteError.unauthorized
        case 422:
            let msg = (try? JSONSerialization.jsonObject(with: d) as? [String: Any])?["error"] as? String
            throw RemoteError.rejected(msg ?? tr("The computer refused that button."))
        default: throw RemoteError.rejected(trf("Unexpected answer (%lld).", code))
        }
    }
}
