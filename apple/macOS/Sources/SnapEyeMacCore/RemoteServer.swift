import Foundation
import Network
import Security

/// What the app gives the remote page; the same contract as `snapeye-remote::Controller`.
public protocol RemoteController: AnyObject, Sendable {
    func state() -> [String: Any]
    func press(_ id: String) -> String?   // nil = ok, otherwise the error text
    /// One Studio request of the wire format (design/STUDIO-PROTOCOL.md), answered by the engine when Studio is open.
    func studio(_ request: [String: Any]) -> [String: Any]
}

public extension RemoteController {
    func studio(_ request: [String: Any]) -> [String: Any] { ["ok": false, "error": "this remote does not take studio requests"] }
}

/// What a paired phone may ask of Studio. It controls the show and looks at its pictures; it never hands the Mac a file path to
/// open (a picture layer or a clip from the Mac's disk would put that file on the program, where the phone can see it).
public enum StudioRemotePolicy {
    public static let operations: Set<String> = ["state", "press", "set_option", "catalog", "picture", "thumbnail", "design_preview"]
    static let fileKeys: Set<String> = ["path", "image", "dir", "file", "thumbnail_path", "keys_file"]

    /// Why this request is refused, or nil when a paired phone may make it.
    public static func refusal(_ request: [String: Any]) -> String? {
        guard let op = request["op"] as? String, operations.contains(op) else { return "this remote does not take that request" }
        return carriesAFile(request) ? "files on the computer are chosen on the computer" : nil
    }

    private static func carriesAFile(_ value: Any) -> Bool {
        if let object = value as? [String: Any] {
            return object.contains { key, inner in
                if fileKeys.contains(key), let s = inner as? String, !s.isEmpty { return true }
                return carriesAFile(inner)
            }
        }
        if let list = value as? [Any] { return list.contains(where: carriesAFile) }
        return false
    }
}

public struct HTTPRequest { public var method, target: String; public var headers: [String: String]; public var body: Data }
public struct HTTPResponse {
    public var status: Int; public var headers: [String: String]; public var body: Data
    func serialized() -> Data {
        let reason = [200: "OK", 303: "See Other", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 422: "Unprocessable Entity"][status] ?? "OK"
        var h = headers; h["Content-Length"] = "\(body.count)"; h["Connection"] = "close"
        var out = "HTTP/1.1 \(status) \(reason)\r\n"
        for (k, v) in h.sorted(by: { $0.key < $1.key }) { out += "\(k): \(v)\r\n" }
        return Data((out + "\r\n").utf8) + body
    }
}

/// Request handling with no sockets, so every rule is unit-tested. Same rules as the Rust remote:
/// every request needs the token cookie; `?t=` on `/` sets it; POST needs `X-SnapEye`.
public final class RemoteRouter: @unchecked Sendable {
    public static let cookieName = "snapeye_remote"
    let token: String
    let controller: RemoteController      // held: the app hands in a bridge nothing else keeps
    let page: String
    public init(token: String, controller: RemoteController, page: String = RemoteRouter.defaultPage) {
        self.token = token; self.controller = controller; self.page = page
    }

    public static func newToken() -> String {
        var b = [UInt8](repeating: 0, count: 16)
        _ = SecRandomCopyBytes(kSecRandomDefault, b.count, &b)
        return b.map { String(format: "%02x", $0) }.joined()
    }
    public static func pairingURL(host: String, port: UInt16, token: String) -> String { "http://\(host):\(port)/?t=\(token)" }

    static func constantEq(_ a: String, _ b: String) -> Bool {
        let x = Array(a.utf8), y = Array(b.utf8)
        var diff = x.count ^ y.count
        for i in 0..<max(x.count, y.count) { diff |= Int((i < x.count ? x[i] : 0) ^ (i < y.count ? y[i] : 0)) }
        return diff == 0
    }

    private func text(_ code: Int, _ s: String) -> HTTPResponse {
        HTTPResponse(status: code, headers: ["Content-Type": "text/plain; charset=utf-8", "Cache-Control": "no-store"], body: Data(s.utf8))
    }
    private func json(_ code: Int, _ o: Any) -> HTTPResponse {
        HTTPResponse(status: code, headers: ["Content-Type": "application/json", "Cache-Control": "no-store"],
                     body: (try? JSONSerialization.data(withJSONObject: o, options: [.sortedKeys])) ?? Data("{}".utf8))
    }

    public func handle(_ req: HTTPRequest) -> HTTPResponse {
        let parts = req.target.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false)
        let path = String(parts[0])
        let query = parts.count > 1 ? String(parts[1]) : ""
        if req.method == "GET", path == "/",
           let t = query.split(separator: "&").compactMap({ kv -> String? in
               let p = kv.split(separator: "=", maxSplits: 1); return p.count == 2 && p[0] == "t" ? String(p[1]) : nil }).first,
           Self.constantEq(t, token) {
            return HTTPResponse(status: 303, headers: ["Location": "/", "Cache-Control": "no-store",
                "Set-Cookie": "\(Self.cookieName)=\(token); Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000"], body: Data())
        }
        let cookie = (req.headers["cookie"] ?? "").split(separator: ";").compactMap { kv -> String? in
            let p = kv.trimmingCharacters(in: .whitespaces).split(separator: "=", maxSplits: 1)
            return p.count == 2 && p[0] == Self.cookieName ? String(p[1]) : nil }.first
        guard let c = cookie, Self.constantEq(c, token) else {
            return text(401, String(localized: "This is the SnapEye remote. Open the link or scan the code shown in SnapEye's settings."))
        }
        switch (req.method, path) {
        case ("GET", "/"):
            return HTTPResponse(status: 200, headers: ["Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store",
                "X-Content-Type-Options": "nosniff", "Referrer-Policy": "no-referrer",
                "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'"],
                body: Data(page.utf8))
        case ("GET", "/api/state"):
            return json(200, controller.state())
        case ("POST", "/api/press"):
            guard req.headers["x-snapeye"] != nil else { return text(403, "missing header") }
            guard req.body.count <= 4096, let o = try? JSONSerialization.jsonObject(with: req.body) as? [String: Any],
                  let id = o["id"] as? String else { return text(400, "expected {\"id\": \"...\"}") }
            if let err = controller.press(id) { return json(422, ["ok": false, "error": err]) }
            return json(200, ["ok": true])
        case ("POST", "/api/studio"):
            guard req.headers["x-snapeye"] != nil else { return text(403, "missing header") }
            guard req.body.count <= 4096, let o = try? JSONSerialization.jsonObject(with: req.body) as? [String: Any] else { return text(400, "expected a JSON request") }
            let reply = controller.studio(o)
            return json(reply["ok"] as? Bool == false ? 422 : 200, reply)
        default:
            return text(404, "not found")
        }
    }

    public static let defaultPage = """
    <!doctype html><meta name=viewport content="width=device-width,initial-scale=1"><title>SnapEye remote</title>
    <style>body{font:17px -apple-system,system-ui;margin:16px;background:Canvas;color:CanvasText}
    button{display:block;width:100%;margin:8px 0;padding:16px;font-size:18px;border-radius:14px;border:1px solid GrayText;background:ButtonFace;color:ButtonText}
    button.on{border-color:AccentColor;border-width:2px}</style><h1 id=t>SnapEye</h1><div id=c></div>
    <script>async function load(){const s=await (await fetch('/api/state')).json();t.textContent=s.title||'SnapEye';
    c.innerHTML='';for(const b of s.controls||[]){const e=document.createElement('button');e.textContent=b.label;if(b.active)e.className='on';
    e.onclick=async()=>{await fetch('/api/press',{method:'POST',headers:{'X-SnapEye':'1'},body:JSON.stringify({id:b.id})});load()};c.append(e)}}
    load();setInterval(load,2000)</script>
    """
}

/// The listener. Off unless `start` is called; plain HTTP for a trusted home network (like Windows).
public final class RemoteServer: @unchecked Sendable {
    private var listener: NWListener?
    private let router: RemoteRouter
    private let queue = DispatchQueue(label: "snapeye.remote")
    public private(set) var port: UInt16 = 0

    public init(router: RemoteRouter) { self.router = router }

    /// Port 0 picks a free one (used by tests).
    public func start(port: UInt16, loopbackOnly: Bool = false) async throws {
        let params = NWParameters.tcp
        if loopbackOnly { params.requiredInterfaceType = .loopback }
        let l = try NWListener(using: params, on: port == 0 ? .any : NWEndpoint.Port(rawValue: port)!)
        l.newConnectionHandler = { [weak self] c in self?.serve(c) }
        try await withCheckedThrowingContinuation { (k: CheckedContinuation<Void, Error>) in
            let flag = Flag()
            l.stateUpdateHandler = { state in
                guard !flag.done else { return }
                switch state {
                case .ready: flag.done = true; k.resume()
                case .failed(let e): flag.done = true; k.resume(throwing: e)
                default: break
                }
            }
            l.start(queue: queue)
        }
        self.port = l.port?.rawValue ?? port
        listener = l
    }

    public func stop() { listener?.cancel(); listener = nil }

    private func serve(_ c: NWConnection) {
        c.start(queue: queue)
        var buf = Data()
        func read() {
            c.receive(minimumIncompleteLength: 1, maximumLength: 16_384) { [weak self] data, _, done, err in
                guard let self else { return c.cancel() }
                if let d = data { buf.append(d) }
                if buf.count > 32_768 { return c.cancel() }
                if let req = Self.parse(buf) {
                    c.send(content: self.router.handle(req).serialized(), completion: .contentProcessed { _ in c.cancel() })
                } else if done || err != nil { c.cancel() } else { read() }
            }
        }
        read()
    }

    /// Returns nil until the whole request (headers + Content-Length body) has arrived.
    static func parse(_ data: Data) -> HTTPRequest? {
        guard let end = data.range(of: Data("\r\n\r\n".utf8)),
              let head = String(data: data[..<end.lowerBound], encoding: .utf8) else { return nil }
        let lines = head.components(separatedBy: "\r\n")
        let first = lines[0].split(separator: " ")
        guard first.count >= 2 else { return nil }
        var headers: [String: String] = [:]
        for l in lines.dropFirst() { if let i = l.firstIndex(of: ":") { headers[l[..<i].lowercased()] = l[l.index(after: i)...].trimmingCharacters(in: .whitespaces) } }
        let len = Int(headers["content-length"] ?? "0") ?? 0
        let body = data[end.upperBound...]
        guard body.count >= len else { return nil }
        return HTTPRequest(method: String(first[0]), target: String(first[1]), headers: headers, body: Data(body.prefix(len)))
    }
}

final class Flag: @unchecked Sendable { var done = false }
