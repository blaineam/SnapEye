import CryptoKit
import MillerSuite
import XCTest
@testable import SnapEyeKit

/// Certificates made for these tests, laid out like the App Store's: root, issuer, signing certificate. The signing ones are valid
/// through 2026 only, so at `now` below (January 2027) they have expired. No private key is kept.
private enum TestCertificate {
    static let root = der("MIIBXjCCAQWgAwIBAgIBATAKBggqhkjOPQQDAjAXMRUwEwYDVQQDDAxFeGFtcGxlIFJvb3QwHhcNMjAwMTAxMDAwMDAwWhcNNDAwMTAxMDAwMDAwWjAXMRUwEwYDVQQDDAxFeGFtcGxlIFJvb3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAT9vaiPqO93H+6wYfGf5w+de/nU8f//7aD4RxIXoBRdsGA+2IgIvwR3jtk9VIcML08l4Y0q5EbZcX6qGYLUXbLso0IwQDAPBgNVHRMBAf8EBTADAQH/MA4GA1UdDwEB/wQEAwIBBjAdBgNVHQ4EFgQUogIm1hohVhbnyaCHsugNf5+bh8UwCgYIKoZIzj0EAwIDRwAwRAIgMwiQLRk0UxapRLPvuN4/UyNGAwhYifPTSv1UEmr2Xu0CICdWACu6+QH9c6SBbdrOsBjxy0Ou4yA8OCWsJ22AfR+o")
    static let otherRoot = der("MIIBWzCCAQGgAwIBAgIBAjAKBggqhkjOPQQDAjAVMRMwEQYDVQQDDApPdGhlciBSb290MB4XDTIwMDEwMTAwMDAwMFoXDTQwMDEwMTAwMDAwMFowFTETMBEGA1UEAwwKT3RoZXIgUm9vdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABAeKCdayRfIVauKeNuYNduLPKl9+T1SnQrAsjKpZcUBbKvk+yjTRrsMzvdlYs/GZWVHq8JDyOeG4iFGmlas5LtSjQjBAMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgEGMB0GA1UdDgQWBBS3+rfsZGWlZtovQcENUW6fBU1NujAKBggqhkjOPQQDAgNIADBFAiB02wtQXPhYkR12KV7+8JVSQje9+xcZ8usu5c8HS6rEsgIhAOUNJoEBHVYjY4Tkz7odw5pHKFmFwKdhg+XvDulfT2nK")
    /// Carries the App Store issuer mark.
    static let issuer = der("MIIBnDCCAUOgAwIBAgIBAzAKBggqhkjOPQQDAjAXMRUwEwYDVQQDDAxFeGFtcGxlIFJvb3QwHhcNMjAwMTAxMDAwMDAwWhcNNDAwMTAxMDAwMDAwWjAfMR0wGwYDVQQDDBRFeGFtcGxlIFN0b3JlIElzc3VlcjBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABIiGYyXzdymsi3tzAkScK99ATSedVJqhtUyiBsbK1CVZEbsSF39RlXEgMaZeoI0SD3IVxYEih+bZjtlhK3E2+4ujeDB2MBIGA1UdEwEB/wQIMAYBAf8CAQAwDgYDVR0PAQH/BAQDAgEGMB0GA1UdDgQWBBQurXQubOYGrTsAc1fJfkPUbj9zWjAfBgNVHSMEGDAWgBSiAibWGiFWFufJoIey6A1/n5uHxTAQBgoqhkiG92NkBgIBBAIFADAKBggqhkjOPQQDAgNHADBEAiBiJWN8T4cHMnN8S3rnL8wvpm/aCSTVamo7rbvlEgwB3wIgQlkBExB0yHrc6YQqFMfjjI4ZYcaKdecvy8IOH/VnKes=")
    static let plainIssuer = der("MIIBizCCATGgAwIBAgIBBDAKBggqhkjOPQQDAjAXMRUwEwYDVQQDDAxFeGFtcGxlIFJvb3QwHhcNMjAwMTAxMDAwMDAwWhcNNDAwMTAxMDAwMDAwWjAfMR0wGwYDVQQDDBRFeGFtcGxlIFBsYWluIElzc3VlcjBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABC0Y3bshic8cRG0EauAloSgE7GY6g6QtIqZt2jrX6ZwTmJt0gsZGpjW5mRJtc9y0LxPYSuEX7t5EKO6IajZVpeGjZjBkMBIGA1UdEwEB/wQIMAYBAf8CAQAwDgYDVR0PAQH/BAQDAgEGMB0GA1UdDgQWBBR9bb1ESgejwPsmALfomWc7GUVcIjAfBgNVHSMEGDAWgBSiAibWGiFWFufJoIey6A1/n5uHxTAKBggqhkjOPQQDAgNIADBFAiEA4Nh9GkKmdKeOqasCyhKgETsPOqkGpMJusxIrjYDK1vcCIHQaBUCN1d8BMiD9Hw/SfHRNl82oRhcv7XF6H0aEymMl")
    /// Carries the App Store signing mark; issued by `issuer`.
    static let signing = der("MIIBoDCCAUagAwIBAgIBBTAKBggqhkjOPQQDAjAfMR0wGwYDVQQDDBRFeGFtcGxlIFN0b3JlIElzc3VlcjAeFw0yNjAxMDEwMDAwMDBaFw0yNzAxMDEwMDAwMDBaMCAxHjAcBgNVBAMMFUV4YW1wbGUgU3RvcmUgU2lnbmluZzBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABNlZP70hca+CCQljmorcQvxvpT4Qs1ZEb3gJifdEzc5IeXNVMoqEiQH/s6MA6Wl+3UA/divJOJsiLgFKJWXM62qjcjBwMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMB0GA1UdDgQWBBQm5prI6ugAR4P0OJ7sbtADfJrSKDAfBgNVHSMEGDAWgBQurXQubOYGrTsAc1fJfkPUbj9zWjAQBgoqhkiG92NkBgsBBAIFADAKBggqhkjOPQQDAgNIADBFAiBnKYMoo+5+gfll4LpyjCxxcsQKGfuL/UH8HYHiex62ngIhAPNkWdziwKWEBHcKIP6KK7SNBmGcCgZFO8Jwx1EzIPWX")
    /// Issued by `issuer`, without the mark. An unrelated extension holds the mark's bytes as its value.
    static let unmarkedSigning = der("MIIBpDCCAUmgAwIBAgIBBjAKBggqhkjOPQQDAjAfMR0wGwYDVQQDDBRFeGFtcGxlIFN0b3JlIElzc3VlcjAeFw0yNjAxMDEwMDAwMDBaFw0yNzAxMDEwMDAwMDBaMCAxHjAcBgNVBAMMFUV4YW1wbGUgT3RoZXIgU2lnbmluZzBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABGWWgLxzaUCTm5SlmMWTCLiZaV5irepkmDxYkY0RJ5/TERICFdbyAcrQm1KQ85dKV/65ZVya0DwjhTNe0jaLep2jdTBzMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMB0GA1UdDgQWBBT/+ZxU/2g3ZofzmweOGIZaQYIEljAfBgNVHSMEGDAWgBQurXQubOYGrTsAc1fJfkPUbj9zWjATBgMqAwQEDAYKKoZIhvdjZAYLATAKBggqhkjOPQQDAgNJADBGAiEA0pgQUU1m9+T8MK4V21iC5YRqNgH4qrPxN2jFLescDbECIQDKhNJ7NkVSnOtgly2BXdAmLOi7R6DyfFQxekYM9ciAXw==")
    /// Carries the mark, but issued by `plainIssuer`.
    static let signingFromPlainIssuer = der("MIIBnzCCAUagAwIBAgIBBzAKBggqhkjOPQQDAjAfMR0wGwYDVQQDDBRFeGFtcGxlIFBsYWluIElzc3VlcjAeFw0yNjAxMDEwMDAwMDBaFw0yNzAxMDEwMDAwMDBaMCAxHjAcBgNVBAMMFUV4YW1wbGUgVGhpcmQgU2lnbmluZzBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABC9fg25x/D6WCbIwTvA0nuYFn4VZ1bLjCSScTGkF8kqZxZvlU6cbA7BWmx22s4oRZR3iVsq8eH8tuqScXpLHkMijcjBwMAwGA1UdEwEB/wQCMAAwDgYDVR0PAQH/BAQDAgeAMB0GA1UdDgQWBBTrExoFmjdHmFQYpS2M7ilunJQO+zAfBgNVHSMEGDAWgBR9bb1ESgejwPsmALfomWc7GUVcIjAQBgoqhkiG92NkBgsBBAIFADAKBggqhkjOPQQDAgNHADBEAiBzvNuDKdzF2vCgCH8b/8KQKTsJc4XBK7boKWBc2UN71wIgIBXN7tX5TXlfhyFU2E5lnkW9S6j0O/zdbIew16PMiGA=")

    private static func der(_ base64: String) -> Data { Data(base64Encoded: base64)! }
}

/// What a shared plan has to prove before it opens Studio: certificates that are Apple's and were valid when Apple signed, and no refund.
final class PurchaseChecksTests: XCTestCase {
    /// Stands in for a signing certificate with an end date.
    private struct ExpiringKey: SuiteTrust {
        let key: P256.Signing.PublicKey
        var until = Date.distantFuture
        func leafKey(chain: [Data], at date: Date) throws -> P256.Signing.PublicKey {
            guard date <= until else { throw SuiteError.untrustedChain }
            return key
        }
    }
    /// The app that sold the plan, with what the App Store tells it.
    private struct Seller: SuiteOwnSource {
        var bought: [String] = [], refunded: [String] = []
        func currentTransactions() async -> [SuiteJWSPair] { bought.map { SuiteJWSPair(transaction: $0, renewal: nil) } }
        func revokedTransactions() async -> [String] { refunded }
    }

    private let apple = P256.Signing.PrivateKey()
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let seller = "com.blainemiller.Luma"
    private func at(_ days: Double) -> Date { now.addingTimeInterval(days * 86_400) }

    private func url64(_ data: Data) -> String {
        data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
    /// One paid period (or the lifetime purchase) as the App Store signs it. Days count from `now`.
    private func signed(_ period: SuitePeriod = .yearly, id: String = "1", on signedDay: Double?, refundedOn: Double? = nil,
                        by signer: P256.Signing.PrivateKey? = nil) throws -> String {
        var payload: [String: Any] = ["bundleId": seller, "productId": SuiteProductID(bundleID: seller, tier: .ultimate, period: period).string,
                                      "originalTransactionId": "7", "transactionId": id, "environment": "Production"]
        if period != .lifetime { payload["expiresDate"] = at(300).timeIntervalSince1970 * 1000 }
        if let signedDay { payload["signedDate"] = at(signedDay).timeIntervalSince1970 * 1000 }
        if let refundedOn { payload["revocationDate"] = at(refundedOn).timeIntervalSince1970 * 1000 }
        let body = try url64(JSONSerialization.data(withJSONObject: ["alg": "ES256", "x5c": ["AA=="]])) + "." + url64(JSONSerialization.data(withJSONObject: payload))
        return try body + "." + url64((signer ?? apple).signature(for: Data(body.utf8)).rawRepresentation)
    }
    private func verifier(until: Date = .distantFuture) -> SuiteVerifier {
        SuiteVerifier(trust: ExpiringKey(key: apple.publicKey, until: until), allowedBundleIDs: SharedPlans.sellers)
    }
    private func access(_ stores: [any SuiteEntitlementStore], own: Seller? = nil) -> SuiteAccess {
        let moment = now
        return SuiteAccess(verifier: verifier(), stores: stores, own: own, catalog: SuiteCatalog(families: [SharedPlans.bundleID: .utility]),
                           family: .utility, clock: { moment })
    }
    private func assertUntrusted<T>(_ body: @autoclosure () throws -> T, _ message: String = "", line: UInt = #line) {
        XCTAssertThrowsError(try body(), message, line: line) { XCTAssertEqual($0 as? SuiteError, .untrustedChain, message, line: line) }
    }

    // MARK: Apple's certificates

    func testTheCertificatesCountWhenTheyWereValidAtTheSigning() throws {
        let trust = AppleChainTrust(rootCertificateDER: TestCertificate.root), june = at(-200)
        let chain = [TestCertificate.signing, TestCertificate.issuer, TestCertificate.root]
        XCTAssertEqual(try trust.leafKey(chain: chain, at: june).x963Representation.count, 65)
        assertUntrusted(try trust.leafKey(chain: chain, at: now), "expired")
        let other = AppleChainTrust(rootCertificateDER: TestCertificate.otherRoot)
        assertUntrusted(try other.leafKey(chain: chain, at: june), "another root")
    }

    func testBothOfApplesMarksAreNeeded() {
        let trust = AppleChainTrust(rootCertificateDER: TestCertificate.root), june = at(-200)
        assertUntrusted(try trust.leafKey(chain: [TestCertificate.unmarkedSigning, TestCertificate.issuer, TestCertificate.root], at: june), "signing certificate")
        assertUntrusted(try trust.leafKey(chain: [TestCertificate.signingFromPlainIssuer, TestCertificate.plainIssuer, TestCertificate.root], at: june), "issuer")
        assertUntrusted(try trust.leafKey(chain: [TestCertificate.signingFromPlainIssuer, TestCertificate.issuer, TestCertificate.plainIssuer, TestCertificate.root], at: june),
                        "a marked certificate that issued nothing here")
        assertUntrusted(try trust.leafKey(chain: [TestCertificate.root], at: june), "a single certificate")
    }

    // MARK: the signing date

    func testAPurchaseOutlivesTheCertificateItWasSignedWith() throws {
        let checks = verifier(until: at(-100))
        XCTAssertTrue(try checks.verify(transactionJWS: signed(.lifetime, on: -200), renewalJWS: nil, at: now).isLifetime)
        assertUntrusted(try checks.verify(transactionJWS: signed(.lifetime, on: -50), renewalJWS: nil, at: now), "signed after the certificate ended")
        assertUntrusted(try checks.verify(transactionJWS: signed(.lifetime, on: nil), renewalJWS: nil, at: now), "no signing date: today decides")
    }

    func testASigningDateInTheFutureIsRefusedBeyondAClockError() throws {
        XCTAssertTrue(try verifier().verify(transactionJWS: signed(.lifetime, on: 0.6), renewalJWS: nil, at: now).isLifetime)
        assertUntrusted(try verifier().verify(transactionJWS: signed(.lifetime, on: 2), renewalJWS: nil, at: now))
    }

    // MARK: refunds

    /// The app that sold the plan passes Apple's word on, and every other copy of it goes.
    func testARefundedPlanIsTakenBackEverywhere() async throws {
        for period in [SuitePeriod.yearly, .lifetime] {
            let held = try verifier().verify(transactionJWS: signed(period, on: -30), renewalJWS: nil, at: now)
            let shared = InMemoryEntitlementStore(name: "shared", value: held), device = InMemoryEntitlementStore(name: "device", value: held)
            let before = await access([device]).refresh()
            XCTAssertEqual(before, held)
            let sold = await access([shared], own: Seller(refunded: [try signed(period, on: -1, refundedOn: -2)])).refresh()
            XCTAssertNil(sold)
            let here = await access([device, shared]).refresh()
            XCTAssertNil(here, "another device, with a copy of its own")
            let left = try await device.load(), proofs = try await device.loadRevocations()
            XCTAssertNil(left); XCTAssertEqual(proofs.count, 1)
        }
    }

    /// All renewals of a subscription share one original transaction id, so only the refunded period may go.
    func testAnotherPeriodOfTheSameSubscriptionStays() async throws {
        let held = try verifier().verify(transactionJWS: signed(id: "2", on: -1), renewalJWS: nil, at: now)
        let shared = InMemoryEntitlementStore(value: held)
        try await shared.saveRevocations([try signed(id: "1", on: 0, refundedOn: 0)])
        let plan = await access([shared]).refresh()
        XCTAssertEqual(plan, held)
    }

    func testAReversedRefundCountsAgain() async throws {
        let shared = InMemoryEntitlementStore()
        try await shared.saveRevocations([try signed(on: -10, refundedOn: -11)])
        let plan = await access([shared], own: Seller(bought: [try signed(on: -1)])).refresh()
        XCTAssertNotNil(plan)
    }

    /// No answer from the App Store, or a refund that Apple did not sign, takes nothing away.
    func testOnlyApplesWordTakesAPlanAway() async throws {
        let held = try verifier().verify(transactionJWS: signed(on: -30), renewalJWS: nil, at: now)
        let forged = try signed(on: 0, refundedOn: 0, by: P256.Signing.PrivateKey())
        for refunded in [[], ["junk"], [forged]] {
            let shared = InMemoryEntitlementStore(value: held)
            let plan = await access([shared], own: Seller(refunded: refunded)).refresh()
            XCTAssertEqual(plan, held)
        }
    }
}
