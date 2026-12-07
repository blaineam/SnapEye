import Foundation

/// Fake snapeye-remote used only with `-SNAPEYE_UITEST`, so UI tests need no network.
final class UITestRemote: URLProtocol {
    nonisolated(unsafe) static var live = false
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}
    override func startLoading() {
        func reply(_ code: Int, _ body: String) {
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: code, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(body.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
        guard request.value(forHTTPHeaderField: "Cookie") == "snapeye_remote=uitest" else { return reply(401, "no") }
        switch request.url!.path {
        case "/api/state":
            reply(200, #"{"title":"SnapEye on my Mac","status":"\#(Self.live ? "recording" : "idle")","live":\#(Self.live),"controls":[{"id":"record","label":"Record","active":\#(Self.live),"primary":true},{"id":"shot","label":"Screenshot"}]}"#)
        case "/api/press":
            if request.value(forHTTPHeaderField: "X-SnapEye") == "1" { Self.live.toggle(); reply(200, #"{"ok":true}"#) } else { reply(403, "x") }
        case "/api/studio":   // a computer running Studio, as small as the shared client needs it
            reply(200, #"{"ok":true,"state":{"title":"Studio","status":"","live":false,"controls":[],"options":[],"items":[{"kind":"scene","id":"wide","name":"Wide","program":true,"preview":false}],"preview":{}}}"#)
        default: reply(404, "x")
        }
    }
}
