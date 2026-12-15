package com.blainemiller.snapeye.remote

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The computer's plan as the phone reads it (design/studio-paid.md): shown, never decided, never destructive. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PlanTest {
    private val free = """{"kind":"entitlement","id":"entitlement","plan":"free","paid":false,"locked":["recording","live"],"enforced":true}"""
    private val lifetime = """{"kind":"entitlement","id":"entitlement","plan":"active","paid":true,"source":"licence","locked":[],"enforced":true}"""
    private val dated = """{"kind":"entitlement","id":"entitlement","plan":"trial","paid":true,"source":"play","expires_at":1767225600,"locked":[],"enforced":true}"""
    private fun state(item: String?) = RemoteState.parse(JSONObject(
        """{"title":"Studio","status":"Ready","live":false,"controls":[{"id":"record","label":"Record"}],
            "items":[{"kind":"scene","id":"a","name":"A"}${item?.let { ",$it" } ?: ""}]}"""))

    @Test fun `a free plan locks recording and going live`() {
        val p = state(free).plan!!
        assertTrue(p.preview); assertTrue(p.locks("recording")); assertTrue(p.locks("live"))
        assertNull(p.source); assertNull(p.expiresAt)
    }

    @Test fun `a lifetime grant has no end and locks nothing`() {
        val p = state(lifetime).plan!!
        assertFalse(p.preview); assertFalse(p.locks("recording")); assertNull(p.expiresAt); assertEquals("licence", p.source)
    }

    @Test fun `a dated trial carries its end`() {
        val p = state(dated).plan!!
        assertEquals(1767225600L, p.expiresAt); assertEquals("trial", p.plan); assertFalse(p.locks("live"))
    }

    @Test fun `a computer that says nothing about a plan draws no locks`() {
        assertNull(state(null).plan)
        // An engine whose app has not spoken is not enforcing: nothing is locked, no preview mark.
        val off = state("""{"kind":"entitlement","plan":"free","paid":false,"locked":["recording","live"],"enforced":false}""").plan!!
        assertFalse(off.locks("recording")); assertFalse(off.preview)
    }

    @Test fun `only the engine's refusal is a paywall`() {
        val r = paidFeatureRefusal("""{"ok":false,"error":"Recording and going live need SnapEye Studio.","code":"paid_feature","feature":"recording","plan":"expired"}""")!!
        assertEquals("recording", r.feature); assertEquals("expired", r.plan)
        assertNull(paidFeatureRefusal("""{"ok":false,"error":"no such button"}"""))
        assertNull(paidFeatureRefusal("not json"))
    }

    private class Refusing : RemoteApi {
        var presses = 0
        override suspend fun state() = RemoteState("Studio", "Ready", false, emptyList())
        override suspend fun press(id: String) { presses++; throw PaidFeatureRequired("x", "recording", "free") }
        override suspend fun studio(request: JSONObject) { throw PaidFeatureRequired("x", "live", "free") }
    }
    private val paired = Paired("aa", "bb", "pin", listOf("192.168.1.20"), 8723, "Studio PC")

    @Test fun `a refused press opens the paywall, not an error banner, and keeps it until dismissed`() = runBlocking {
        val m = RemoteModel(MemoryPairingStore(paired), { Refusing() })
        m.refresh(); m.press("record")
        var u = m.ui.value as RemoteUi.Connected
        assertEquals("recording", u.paywall!!.feature); assertNull(u.error); assertNotNull(u.state)
        m.refresh()                                    // the poll must not close it
        assertNotNull((m.ui.value as RemoteUi.Connected).paywall)
        m.dismissPaywall()
        assertNull((m.ui.value as RemoteUi.Connected).paywall)
        m.studioPress("stream_start")
        u = m.ui.value as RemoteUi.Connected
        assertEquals("live", u.paywall!!.feature)
    }

    private val host = FakeHost()
    @After fun stop() = host.server.shutdown()

    @Test fun `the wire's 422 paid_feature answer becomes the typed refusal`() = runBlocking {
        host.server.enqueue(MockResponse().setResponseCode(422).setBody(
            """{"ok":false,"error":"Recording and going live need SnapEye Studio.","code":"paid_feature","feature":"live","plan":"free"}"""))
        try { RemoteClient(host.paired()).studio(JSONObject().put("op", "press").put("id", "stream_start")); fail() }
        catch (e: PaidFeatureRequired) { assertEquals("live", e.feature) }
    }
}
