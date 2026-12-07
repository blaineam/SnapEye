package com.blainemiller.snapeye

import com.blainemiller.snapeye.remote.Door
import com.blainemiller.snapeye.remote.PinnedTls
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test

/** Android's own TLS stack must do what the desktop JVM does in the unit tests: TLS 1.3, one pinned key. */
class PinnedTlsDeviceTest {
    private val key = HeldCertificate.Builder().ecdsa256().build()
    private val server = MockWebServer().apply {
        useHttps(HandshakeCertificates.Builder().heldCertificate(key).build().sslSocketFactory(), false)
        repeat(2) { enqueue(MockResponse().setBody("""{"ok":true}""")) }
        start()
    }
    @After fun stop() = server.shutdown()

    @Test fun theRightKeyIsAcceptedAndTheConnectionReused() = runBlocking {
        val door = Door(listOf("127.0.0.1"), server.port, PinnedTls.pinOf(key.certificate.publicKey.encoded))
        assertEquals(200, door.send("POST", "/api/press", """{"id":"a"}""").code)
        assertEquals(200, door.send("GET", "/api/state", null).code)
        assertEquals("TLSv1.3", server.takeRequest().handshake!!.tlsVersion.javaName)
        assertEquals(1, server.takeRequest().sequenceNumber)
    }

    @Test fun anotherKeyIsSaidToBeAnotherComputer() = runBlocking {
        val door = Door(listOf("127.0.0.1"), server.port, "0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU")
        val said = runCatching { door.send("GET", "/api/state", null) }.exceptionOrNull()?.message
        val context = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
        assertEquals(context.getString(R.string.err_not_this_computer), said)
        assertEquals(0, server.requestCount)
    }

    @Test fun aComputerThatStaysSilentIsGivenUpOn() = runBlocking {
        java.net.ServerSocket(0).use { silent ->
            val door = Door(listOf("127.0.0.1"), silent.localPort, "0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU")
            val said = kotlinx.coroutines.withTimeout(20_000) { runCatching { door.send("GET", "/api/state", null) }.exceptionOrNull()?.message }
            val context = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
            assertEquals(context.getString(R.string.err_unreachable), said)
        }
    }
}
