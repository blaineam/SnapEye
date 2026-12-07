import Foundation

/// Fake snapeye-remote used only with `-SNAPEYE_UITEST`, so UI tests need no network.
final class UITestRemote: URLProtocol {
    nonisolated(unsafe) static var live = false
    nonisolated(unsafe) static var asked = 0
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}
    override func startLoading() {
        func reply(_ code: Int, _ body: String) {
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: code, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(body.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
        let path = request.url!.path
        // Pairing: the fake computer shows 4821 and allows at once.
        if path == "/pair" { return reply(200, #"{"ticket":"aa11","number":"4821"}"#) }
        if path == "/pair/aa11" {
            Self.asked += 1
            return reply(200, Self.asked < 3 ? #"{"status":"pending"}"# : #"{"status":"allowed","device":"d1","secret":"uitest","computer":"SnapEye on my Mac"}"#)
        }
        guard request.value(forHTTPHeaderField: "Authorization") == "SnapEye d1.uitest" else { return reply(401, "") }
        switch path {
        case "/api/state":
            reply(200, #"{"title":"SnapEye on my Mac","status":"\#(Self.live ? "recording" : "idle")","live":\#(Self.live),"controls":[{"id":"record","label":"Record","active":\#(Self.live),"primary":true},{"id":"shot","label":"Screenshot"}]}"#)
        case "/api/press": Self.live.toggle(); reply(200, #"{"ok":true}"#)
        case "/api/device": Self.asked = 0; reply(204, "")
        case "/api/studio":   // a computer running Studio, as small as the shared client needs it
            reply(200, #"{"ok":true,"state":{"title":"Studio","status":"","live":false,"controls":[],"options":[],"items":[{"kind":"scene","id":"wide","name":"Wide","program":true,"preview":false}],"preview":{}}}"#)
        default: reply(404, "x")
        }
    }
}
