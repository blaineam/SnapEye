import Foundation
import CoreGraphics
import ImageIO

/// The Studio of a paired computer, behind the same `StudioTransport` the on-device engine answers, so the shared StudioView
/// can drive it. `send` blocks until the computer answers (StudioModel calls it off the main thread).
public final class RemoteStudioTransport: StudioTransport, @unchecked Sendable {
    public let pairing: RemotePairing
    private let link: RemoteLink

    public init(pairing: RemotePairing, protocols: [AnyClass]? = nil) {
        self.pairing = pairing
        link = RemoteLink(hosts: pairing.hosts, port: pairing.port, pin: pairing.pin, protocols: protocols)
    }

    public func send(_ request: String) -> String? {
        // A refused press answers 422 with the reason in the body, which the Studio client reads like any reply.
        guard let (data, code) = try? link.perform("api/studio", method: "POST", authorization: pairing.authorization, body: Data(request.utf8), timeout: 8),
              code == 200 || code == 422 else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Whether the computer answers a Studio request at all (it does once Studio is running there).
    public func studioIsThere() async -> Bool {
        await Task.detached { [self] in
            guard let reply = send(#"{"op":"state","slim":true}"#), let o = try? JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any] else { return false }
            return o["ok"] as? Bool == true
        }.value
    }
}

/// Program, preview and strip pictures through the Studio protocol itself (`picture`, `thumbnails_watch`, `thumbnail`), so a
/// paired computer and an engine on this device are asked the same way. Calls block; run them off the main thread.
public enum StudioPictureRequests {
    static func image(_ reply: String?, key: String) -> CGImage? {
        guard let reply, let o = try? JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any], let uri = o[key] as? String,
              let comma = uri.range(of: "base64,"), let data = Data(base64Encoded: String(uri[comma.upperBound...])),
              let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(src, 0, nil)
    }
    private static func json(_ o: [String: Any]) -> String { String(decoding: (try? JSONSerialization.data(withJSONObject: o)) ?? Data(), as: UTF8.self) }

    public static func picture(_ t: StudioTransport, which: String, width: Int = 640) -> CGImage? {
        image(t.send(json(["op": "picture", "which": which, "w": width])), key: "picture")
    }
    public static func watchThumbnails(_ t: StudioTransport, scenes: [String]) {
        _ = t.send(json(["op": "press", "id": "thumbnails_watch", "arg": ["client": "ios-remote", "scenes": scenes, "max_w": 320, "fps": 1], "slim": true]))
    }
    /// Ask for thumbnails under a client name of its own: each client has one request, so the Effects panel's watch
    /// (`effects`) never replaces the strip's.
    public static func watchThumbnails(_ t: StudioTransport, client: String, sources: [String] = [], scenes: [String] = [], maxW: Int = 320, fps: Int = 1) {
        _ = t.send(json(["op": "press", "id": "thumbnails_watch", "arg": ["client": client, "sources": sources, "scenes": scenes, "max_w": maxW, "fps": fps], "slim": true]))
    }
    public static func unwatchThumbnails(_ t: StudioTransport, client: String) {
        _ = t.send(json(["op": "press", "id": "thumbnails_unwatch", "arg": ["client": client], "slim": true]))
    }
    public static func thumbnail(_ t: StudioTransport, id: String, width: Int = 320) -> CGImage? {
        image(t.send(json(["op": "thumbnail", "id": id, "format": "jpeg", "w": width])), key: "thumbnail")
    }
}
