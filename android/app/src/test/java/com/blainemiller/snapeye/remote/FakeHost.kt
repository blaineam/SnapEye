package com.blainemiller.snapeye.remote

import okhttp3.mockwebserver.MockWebServer
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate

/** A computer as the phone meets it: HTTPS with a self-signed ECDSA P-256 key of its own. */
class FakeHost(val server: MockWebServer = MockWebServer()) {
    private val key = HeldCertificate.Builder().ecdsa256().build()
    val pin = PinnedTls.pinOf(key.certificate.publicKey.encoded)

    init {
        server.useHttps(HandshakeCertificates.Builder().heldCertificate(key).build().sslSocketFactory(), false)
    }

    fun paired(secret: String = "5ec12e7a", hosts: List<String> = listOf("127.0.0.1")) =
        Paired("de71ce00", secret, pin, hosts, server.port, "Studio PC")

    fun link(pin: String = this.pin, code: String = "0123456789abcdef0123456789abcdef") =
        "snapeye://pair?v=2&h=127.0.0.1&p=${server.port}&k=$pin&c=$code"
}
