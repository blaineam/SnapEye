package com.blainemiller.snapeye.remote

import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** The phone remote of `crates/snapeye-remote`, with a fake server that behaves like it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RemoteClientTest {
    private val host = FakeHost()
    private val server get() = host.server
    @After fun stop() = server.shutdown()
    private fun client() = RemoteClient(host.paired())

    private val state = """{"title":"SnapEye","status":"Ready","live":false,"controls":[
        {"id":"screen","label":"Take a screenshot","primary":true},
        {"id":"record","label":"Start recording","active":false}]}"""

    @Test fun `the computer's buttons are read when no Studio is open`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(404))
        server.enqueue(MockResponse().setBody(state).addHeader("Content-Type", "application/json"))
        val s = client().state()
        assertEquals("/api/studio", server.takeRequest().path)
        assertEquals("/api/state", server.takeRequest().path)
        assertEquals("Ready", s.status)
        assertEquals(listOf("screen", "record"), s.controls.map { it.id })
        assertTrue(s.controls[0].primary)
        assertEquals(false, s.live)
    }

    @Test fun `a press carries the id`() = runBlocking {
        server.enqueue(MockResponse().setBody("""{"ok":true}"""))
        client().press("record")
        val r = server.takeRequest()
        assertEquals("POST", r.method)
        assertEquals("/api/press", r.path)
        assertEquals("""{"id":"record"}""", r.body.readUtf8())
    }

    @Test fun `a refused press shows the host's reason`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(422).setBody("""{"ok":false,"error":"there is no button called x"}"""))
        try { client().press("x"); fail() } catch (e: RemoteException) {
            assertEquals("there is no button called x", e.message)
        }
    }

    @Test fun `a removed phone says to pair again`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(401))
        try { client().state(); fail() } catch (e: RemoteException) {
            assertTrue(e.message!!, e.message!!.contains("Pair it again"))
        }
    }

    @Test fun `an unreachable host says to check the network`() = runBlocking {
        val client = client()
        server.shutdown()
        try { client.state(); fail() } catch (e: RemoteException) {
            assertTrue(e.message!!, e.message!!.contains("network"))
        }
    }
}
