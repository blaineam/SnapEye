package com.blainemiller.snapeye.remote

import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** The phone remote of `crates/snapeye-remote`, with a fake server that behaves like it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RemoteClientTest {
    private val server = MockWebServer().apply { start() }
    @After fun stop() = server.shutdown()
    private val base get() = server.url("/").toString().trimEnd('/')

    private val state = """{"title":"SnapEye","status":"Ready","live":false,"controls":[
        {"id":"screen","label":"Take a screenshot","primary":true},
        {"id":"record","label":"Start recording","active":false}]}"""

    @Test fun `a pairing link is read into host and token`() {
        val p = PairingLink.parse("  http://192.168.1.20:7878/?t=abc123  ")!!
        assertEquals("http://192.168.1.20:7878", p.base)
        assertEquals("abc123", p.token)
        assertNull(PairingLink.parse("not a link"))
        assertNull(PairingLink.parse("http://192.168.1.20:7878/"))
        assertNull("only a private network address is a SnapEye host", PairingLink.parse("https://evil.example/?t=abc"))
    }

    @Test fun `pairing keeps the cookie the host sets and sends it afterwards`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(303).addHeader("Location", "/")
            .addHeader("Set-Cookie", "snapeye_remote=tok; Path=/; HttpOnly; SameSite=Strict"))
        server.enqueue(MockResponse().setResponseCode(404))   // not a Studio
        server.enqueue(MockResponse().setBody(state).addHeader("Content-Type", "application/json"))
        val client = RemoteClient(base, "tok")
        client.pair()
        assertEquals("/?t=tok", server.takeRequest().path)
        val s = client.state()
        assertEquals("/api/studio", server.takeRequest().path)
        assertEquals("snapeye_remote=tok", server.takeRequest().getHeader("Cookie"))
        assertEquals("Ready", s.status)
        assertEquals(listOf("screen", "record"), s.controls.map { it.id })
        assertTrue(s.controls[0].primary)
        assertEquals(false, s.live)
    }

    @Test fun `a press carries the marker header and the id`() = runBlocking {
        server.enqueue(MockResponse().setBody("""{"ok":true}"""))
        RemoteClient(base, "tok").press("record")
        val r = server.takeRequest()
        assertEquals("POST", r.method)
        assertEquals("/api/press", r.path)
        assertEquals("1", r.getHeader("X-SnapEye"))
        assertEquals("snapeye_remote=tok", r.getHeader("Cookie"))
        assertEquals("""{"id":"record"}""", r.body.readUtf8())
    }

    @Test fun `a refused press shows the host's reason`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(422).setBody("""{"ok":false,"error":"there is no button called x"}"""))
        try { RemoteClient(base, "tok").press("x"); fail() } catch (e: RemoteException) {
            assertEquals("there is no button called x", e.message)
        }
    }

    @Test fun `a wrong token says to pair again`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(401).setBody("This is the SnapEye remote."))
        try { RemoteClient(base, "bad").state(); fail() } catch (e: RemoteException) {
            assertTrue(e.message!!, e.message!!.contains("pair"))
        }
    }

    @Test fun `an unreachable host says to check the network`() = runBlocking {
        val dead = server.url("/").toString().trimEnd('/')
        server.shutdown()
        try { RemoteClient(dead, "tok").state(); fail() } catch (e: RemoteException) {
            assertTrue(e.message!!, e.message!!.contains("network"))
        }
    }
}
