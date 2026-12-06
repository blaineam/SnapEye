package com.blainemiller.snapeye.remote

import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import com.blainemiller.snapeye.camera.Mailbox
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** The phone-camera mailbox of `snapeye-remote` (`/api/signal/...`), with a host that follows it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class MailboxTest {
    private val answers = HashMap<String, String>()
    private val seen = ArrayList<String>()
    private val server = MockWebServer().apply {
        dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                seen += "${request.method} $path"
                if (path.startsWith("/?t=tok")) return MockResponse().setResponseCode(303).addHeader("Set-Cookie", "snapeye_remote=tok")
                if (request.getHeader("Cookie") != "snapeye_remote=tok") return MockResponse().setResponseCode(401)
                if (request.method == "POST" && request.getHeader("X-SnapEye") != "1") return MockResponse().setResponseCode(403)
                return when {
                    request.method == "GET" && path == "/api/signal/offer/abc123" -> MockResponse().setBody("""{"offer":"1OFFERCODE"}""")
                    request.method == "POST" && path == "/api/signal/answer/abc123" -> {
                        answers["abc123"] = Regex("\"answer\":\"([^\"]+)\"").find(request.body.readUtf8())!!.groupValues[1]
                        MockResponse().setBody("""{"ok":true}""")
                    }
                    else -> MockResponse().setResponseCode(404).setBody("""{"ok":false,"error":"no such connection (it may have expired)"}""")
                }
            }
        }
        start()
    }
    @After fun stop() = server.shutdown()
    private fun url(extra: String) = "http://${server.hostName}:${server.port}/?t=tok$extra"

    @Test fun `a link can name a waiting connection`() {
        assertEquals("abc123", PairingLink.parse(url("&s=abc123"))!!.session)
        assertNull(PairingLink.parse(url(""))!!.session)
        assertNull(PairingLink.parse(url("&s=a/../b"))!!.session)
    }

    @Test fun `the phone fetches the offer and posts its answer by itself`() = runBlocking {
        val link = PairingLink.parse(url("&s=abc123"))!!
        var got: String? = null
        Mailbox.connect(link, RemoteClient(link.base, link.token)) { offer -> got = offer; "1ANSWERCODE" }
        assertEquals("1OFFERCODE", got)
        assertEquals("1ANSWERCODE", answers["abc123"])
        assertTrue(seen.toString(), seen.indexOfFirst { it.startsWith("GET /?t") } < seen.indexOfFirst { it.contains("/offer/") })
    }

    @Test fun `an expired connection is explained`() = runBlocking {
        val link = PairingLink.parse(url("&s=gone"))!!
        try { Mailbox.connect(link, RemoteClient(link.base, link.token)) { "1x" }; fail() } catch (e: RemoteException) {
            assertTrue(e.message, e.message!!.contains("expired"))
        }
        assertNotNull(seen)
    }

    @Test fun `a link without a connection is refused`() = runBlocking {
        val link = PairingLink.parse(url(""))!!
        try { Mailbox.connect(link, RemoteClient(link.base, link.token)) { "1x" }; fail() } catch (e: RemoteException) {
            assertTrue(e.message!!.contains("no waiting connection"))
        }
    }
}
