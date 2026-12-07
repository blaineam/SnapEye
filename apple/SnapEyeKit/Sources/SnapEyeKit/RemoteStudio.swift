import Foundation
import CoreGraphics
import ImageIO

/// The Studio of a paired computer, behind the same `StudioTransport` the on-device engine answers, so the shared StudioView
/// can drive it. `send` blocks until the computer answers (StudioModel calls it off the main thread).
public final class RemoteStudioTransport: StudioTransport, @unchecked Sendable {
    public let pairing: RemotePairing
    private let session: URLSession

    public init(pairing: RemotePairing, session: URLSession = .shared) { self.pairing = pairing; self.session = session }

    public func send(_ request: String) -> String? {
        var r = URLRequest(url: pairing.base.appendingPathComponent("api/studio"), timeoutInterval: 8)
        r.httpMethod = "POST"
        r.setValue("snapeye_remote=\(pairing.token)", forHTTPHeaderField: "Cookie")
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        r.setValue("1", forHTTPHeaderField: "X-SnapEye")
        r.httpShouldHandleCookies = false
        r.httpBody = Data(request.utf8)
        let box = Box(), done = DispatchSemaphore(value: 0)
        session.dataTask(with: r) { data, response, _ in
            // A refused press answers 422 with the reason in the body, which the Studio client reads like any reply.
            if let data, let code = (response as? HTTPURLResponse)?.statusCode, code == 200 || code == 422 { box.value = String(data: data, encoding: .utf8) }
            done.signal()
        }.resume()
        done.wait()
        return box.value
    }

    /// Whether the computer answers a Studio request at all (it does once Studio is running there).
    public func studioIsThere() async -> Bool {
        await Task.detached { [self] in
            guard let reply = send(#"{"op":"state","slim":true}"#), let o = try? JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any] else { return false }
            return o["ok"] as? Bool == true
        }.value
    }

    private final class Box: @unchecked Sendable { var value: String? }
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
    public static func thumbnail(_ t: StudioTransport, id: String) -> CGImage? {
        image(t.send(json(["op": "thumbnail", "id": id, "format": "jpeg", "w": 320])), key: "thumbnail")
    }
}
