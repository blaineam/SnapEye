import Foundation
import Compression

/// A WebRTC session description as the SnapEye phone-camera code.
///
/// Format (same as `docs/app/phone.js`): JSON `{"t": type, "s": sdp}`, deflate-raw, URL-safe base64
/// without padding, prefixed `1` (compressed) or `0` (plain).
public struct SessionDescription: Equatable, Sendable {
    public enum Kind: String, Sendable { case offer, answer }
    public var type: Kind
    public var sdp: String
    public init(type: Kind, sdp: String) { self.type = type; self.sdp = sdp }
}

public enum PhoneCodeError: Error, Equatable, LocalizedError {
    case notACode
    case damaged
    public var errorDescription: String? {
        switch self {
        case .notACode: return tr("That doesn't look like a SnapEye code.")
        case .damaged: return tr("That code is damaged or incomplete. Copy it again in full.")
        }
    }
}

public enum PhoneCode {
    private struct Wire: Codable { var t: String; var s: String }

    public static func encode(_ d: SessionDescription) throws -> String {
        let json = try JSONEncoder().encode(Wire(t: d.type.rawValue, s: d.sdp))
        if let small = Deflate.compress(json), small.count < json.count {
            return "1" + base64URL(small)
        }
        return "0" + base64URL(json)
    }

    /// Accepts a bare code, or a whole link whose fragment/query ends in the code (`#o=…`, `#a=…`).
    public static func decode(_ input: String) throws -> SessionDescription {
        let text = input.filter { !$0.isWhitespace }
        guard let m = text.range(of: "[01][A-Za-z0-9_-]+$", options: .regularExpression) else {
            throw PhoneCodeError.notACode
        }
        let match = String(text[m])
        let flag = match.first!
        guard var bytes = fromBase64URL(String(match.dropFirst())) else { throw PhoneCodeError.damaged }
        if flag == "1" {
            guard let inflated = Deflate.decompress(bytes) else { throw PhoneCodeError.damaged }
            bytes = inflated
        }
        guard let w = try? JSONDecoder().decode(Wire.self, from: bytes),
              !w.t.isEmpty, !w.s.isEmpty,
              let kind = SessionDescription.Kind(rawValue: w.t)
        else { throw PhoneCodeError.damaged }
        return SessionDescription(type: kind, sdp: w.s)
    }

    /// Pulls the offer code out of a camera link such as `https://…/app/camera/#o=CODE`.
    public static func offerCode(fromLink link: String) -> String? {
        let t = link.trimmingCharacters(in: .whitespacesAndNewlines)
        if let r = t.range(of: "#o=") ?? t.range(of: "?o=") ?? t.range(of: "&o=") {
            let rest = t[r.upperBound...]
            return String(rest.prefix { $0 != "&" && $0 != "#" })
        }
        return nil
    }

    static func base64URL(_ d: Data) -> String {
        d.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    static func fromBase64URL(_ s: String) -> Data? {
        var b = s.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while b.count % 4 != 0 { b += "=" }
        return Data(base64Encoded: b)
    }
}

/// Raw deflate (RFC 1951) through the Compression framework (`COMPRESSION_ZLIB` is headerless).
enum Deflate {
    static func compress(_ d: Data) -> Data? { run(d, op: COMPRESSION_STREAM_ENCODE) }
    static func decompress(_ d: Data) -> Data? { run(d, op: COMPRESSION_STREAM_DECODE) }

    private static func run(_ input: Data, op: compression_stream_operation) -> Data? {
        let dummy = UnsafeMutablePointer<UInt8>.allocate(capacity: 1)
        defer { dummy.deallocate() }
        var stream = compression_stream(dst_ptr: dummy, dst_size: 0, src_ptr: UnsafePointer(dummy), src_size: 0, state: nil)
        guard compression_stream_init(&stream, op, COMPRESSION_ZLIB) == COMPRESSION_STATUS_OK else { return nil }
        defer { compression_stream_destroy(&stream) }

        let bufSize = 64 * 1024
        let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: bufSize)
        defer { buf.deallocate() }
        var out = Data()
        var ok = true
        input.withUnsafeBytes { (raw: UnsafeRawBufferPointer) in
            let src = raw.bindMemory(to: UInt8.self).baseAddress ?? UnsafePointer(dummy)
            stream.src_ptr = src
            stream.src_size = input.count
            while true {
                stream.dst_ptr = buf
                stream.dst_size = bufSize
                let status = compression_stream_process(&stream, Int32(COMPRESSION_STREAM_FINALIZE.rawValue))
                out.append(buf, count: bufSize - stream.dst_size)
                if status == COMPRESSION_STATUS_END { break }
                if status == COMPRESSION_STATUS_ERROR { ok = false; break }
            }
        }
        return ok ? out : nil
    }
}
