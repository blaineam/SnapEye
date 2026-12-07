package com.blainemiller.snapeye.remote

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import java.util.Base64
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Remote wire v2: the pin, the pairing code, and the door that sends nothing to the wrong computer. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PairingTest {
    private val host = FakeHost()
    private val server get() = host.server
    @After fun stop() = server.shutdown()

    private val other = "0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU"
    private val ok = MockResponse().setBody("""{"ok":true}""")

    @Test fun `the pin matches the vector every platform shares`() {
        val spki = Base64.getDecoder().decode(
            "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAECJ+flhfWJBXMBOiZ4BZWi8v9Kr1hYEfoHyIfwYoQw2nvokd96fdBJ3CGO+BghmJLXNW4Crkx+hMFEsK28Tvk+g==",
        )
        assertEquals("0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU", PinnedTls.pinOf(spki))
    }

    @Test fun `a pairing code is read, with every address kept`() {
        val code = "0123456789abcdef0123456789abcdef"
        val link = PairingLink.parse(" snapeye://pair?v=2&h=192.168.1.20&h=studio-pc.local&p=8723&k=$other&c=$code ")!!
        assertEquals(listOf("192.168.1.20", "studio-pc.local"), link.hosts)
        assertEquals(8723, link.port)
        assertEquals(other, link.pin)
        assertEquals(code, link.code)
        for (bad in listOf(
            "snapeye://pair?v=1&h=192.168.1.20&p=8723&k=$other&c=$code",
            "snapeye://pair?v=2&p=8723&k=$other&c=$code",
            "snapeye://pair?v=2&h=203.0.113.9&p=8723&k=$other&c=$code",
            "snapeye://pair?v=2&h=evil.example.com&p=8723&k=$other&c=$code",
            "snapeye://pair?v=2&h=a%40b&p=8723&k=$other&c=$code",
            "snapeye://pair?v=2&h=192.168.1.20&p=0&k=$other&c=$code",
            "snapeye://pair?v=2&h=192.168.1.20&p=8723&k=short&c=$code",
            "snapeye://pair?v=2&h=192.168.1.20&p=8723&k=$other&c=12",
            "https://192.168.1.20:8723/?t=abc",
        )) assertNull(bad, PairingLink.parse(bad))
        assertTrue(PairingLink.isOldLink("http://192.168.1.20:7878/?t=abc"))
        assertTrue(PairingLink.isLocalHost("fd12:3456::7"))
        assertTrue(PairingLink.isLocalHost("100.101.1.2"))
    }

    @Test fun `every request carries the phone's own credential, a length, and no cookie`() = runBlocking {
        repeat(2) { server.enqueue(ok) }
        val client = RemoteClient(host.paired())
        client.pressComputer("record")
        client.pressComputer("screen")
        val first = server.takeRequest()
        assertEquals("SnapEye de71ce00.5ec12e7a", first.getHeader("Authorization"))
        assertEquals("""{"id":"record"}""".length.toString(), first.getHeader("Content-Length"))
        assertNull(first.getHeader("Cookie"))
        assertNull(first.getHeader("X-SnapEye"))
        assertNull(first.getHeader("Transfer-Encoding"))
        assertEquals("TLSv1.3", first.handshake!!.tlsVersion.javaName)
        assertEquals("the connection is reused", 1, server.takeRequest().sequenceNumber)
    }

    @Test fun `another computer's key is refused before anything is sent`() = runBlocking {
        server.enqueue(ok)
        val e = runCatching { RemoteClient(host.paired().copy(pin = other)).pressComputer("record") }.exceptionOrNull()
        assertEquals(Say.t(R.string.err_not_this_computer), e?.message)
        assertNull(server.takeRequest(200, TimeUnit.MILLISECONDS))
    }

    @Test fun `an unencrypted computer is not spoken to`() = runBlocking {
        // Answers whatever arrives in plain HTTP, and keeps what it was sent.
        val got = java.io.ByteArrayOutputStream()
        val plain = java.net.ServerSocket(0)
        val serving = kotlin.concurrent.thread {
            plain.accept().use { c ->
                val buffer = ByteArray(4096)
                val n = c.getInputStream().read(buffer)
                if (n > 0) got.write(buffer, 0, n)
                c.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".toByteArray())
            }
        }
        try {
            val e = runCatching { RemoteClient(host.paired().copy(port = plain.localPort)).pressComputer("record") }.exceptionOrNull()
            assertEquals(Say.t(R.string.err_unreachable), e?.message)
            serving.join(5000)
            assertTrue("the credential never left", !got.toString().contains("SnapEye de71ce00"))
        } finally { plain.close() }
    }

    @Test fun `the next address is tried when one does not answer`() = runBlocking {
        server.enqueue(ok)
        RemoteClient(host.paired(hosts = listOf("snapeye-no-such-host", "127.0.0.1"))).pressComputer("record")
        assertEquals("/api/press", server.takeRequest().path)
    }

    @Test fun `redirects are not followed`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(303).addHeader("Location", "/elsewhere"))
        server.enqueue(ok)
        assertNotNull(runCatching { RemoteClient(host.paired()).pressComputer("record") }.exceptionOrNull())
        assertEquals(1, server.requestCount)
    }

    @Test fun `a removed phone is told so, and forgetting asks the computer`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(401))
        server.enqueue(MockResponse().setResponseCode(204))
        val client = RemoteClient(host.paired())
        val e = runCatching { client.pressComputer("record") }.exceptionOrNull()
        assertTrue(e is RemovedFromComputer)
        client.removeThisPhone()
        server.takeRequest()
        val r = server.takeRequest()
        assertEquals("DELETE /api/device", "${r.method} ${r.path}")
    }

    private fun model(store: PairingStore, clock: () -> Long = { 0L }) =
        RemoteModel(store, phoneName = "Pixel 9", askMs = 1, clock = clock)

    private val ticket = MockResponse().setBody("""{"ticket":"abcdef0123","number":"4821"}""")
    private val pending = MockResponse().setBody("""{"status":"pending"}""")

    @Test fun `allowed on the computer, the phone keeps its own secret`() = runBlocking {
        server.enqueue(ticket)
        server.enqueue(pending)
        server.enqueue(MockResponse().setBody("""{"status":"allowed","device":"aa11bb22","secret":"cc33dd44","computer":"Studio PC"}"""))
        val store = MemoryPairingStore()
        val m = model(store)
        m.pairWith(host.link())
        assertEquals("Studio PC", (m.ui.value as RemoteUi.Connected).host)
        assertEquals("cc33dd44", store.load()!!.secret)
        assertEquals(host.pin, store.load()!!.pin)
        val asked = server.takeRequest()
        assertEquals("/pair", asked.path)
        assertNull(asked.getHeader("Authorization"))
        val body = JSONObject(asked.body.readUtf8())
        assertEquals("Pixel 9", body.getString("name"))
        assertEquals("0123456789abcdef0123456789abcdef", body.getString("code"))
        assertEquals("/pair/abcdef0123", server.takeRequest().path)
        assertTrue("never in a log line", !store.load().toString().contains("cc33dd44"))
    }

    private fun refusedWith(vararg replies: MockResponse, clock: () -> Long = { 0L }): String? = runBlocking {
        replies.forEach { server.enqueue(it) }
        val store = MemoryPairingStore()
        val m = model(store, clock)
        m.pairWith(host.link())
        assertNull(store.load())
        (m.ui.value as RemoteUi.Unpaired).error
    }

    @Test fun `denied, expired, busy and slow are each explained`() {
        assertEquals(Say.t(R.string.err_denied), refusedWith(ticket, MockResponse().setBody("""{"status":"denied"}""")))
        assertEquals(Say.t(R.string.err_code_expired), refusedWith(MockResponse().setResponseCode(401)))
        assertEquals(Say.t(R.string.err_code_expired), refusedWith(ticket, MockResponse().setResponseCode(401)))
        assertEquals(Say.t(R.string.err_pair_waiting), refusedWith(MockResponse().setResponseCode(409)))
        assertEquals(Say.t(R.string.err_busy_wait), refusedWith(MockResponse().setResponseCode(429).addHeader("Retry-After", "60")))
        var now = 0L
        assertEquals(Say.t(R.string.err_pair_timeout), refusedWith(ticket, pending, clock = { now += 61_000; now }))
    }

    @Test fun `old links say to update the computer`() = runBlocking {
        val m = model(MemoryPairingStore())
        m.pairWith("http://192.168.1.20:7878/?t=abc")
        assertEquals(Say.t(R.string.err_old_link), (m.ui.value as RemoteUi.Unpaired).error)
    }

    @Test fun `a wrong key stops pairing with no way to go on`() {
        runBlocking {
            val m = model(MemoryPairingStore())
            m.pairWith(host.link(pin = other))
            assertEquals(Say.t(R.string.err_not_this_computer), (m.ui.value as RemoteUi.Unpaired).error)
            assertEquals(0, server.requestCount)
        }
    }
}
