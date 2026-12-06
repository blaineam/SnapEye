package com.blainemiller.snapeye.remote

import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RemoteModelTest {
    private class Fake(var fail: RemoteException? = null) : RemoteApi {
        val pressed = mutableListOf<String>()
        var recording = false
        override suspend fun pair() { fail?.let { throw it } }
        override suspend fun state(): RemoteState {
            fail?.let { throw it }
            return RemoteState("SnapEye", if (recording) "Recording" else "Ready", recording,
                listOf(Control("record", if (recording) "Stop recording" else "Start recording", recording, false)))
        }
        override suspend fun press(id: String) { fail?.let { throw it }; pressed += id; recording = !recording }
        override suspend fun offer(id: String) = "1x"
        override suspend fun sendAnswer(id: String, code: String) = Unit
    }
    private val link = "http://192.168.1.20:7878/?t=abc"

    @Test fun `pairing remembers the host only when it worked`() = runBlocking {
        val store = MemoryPairingStore()
        val bad = RemoteModel(store, { Fake(RemoteException("Can't reach SnapEye.")) })
        bad.pairWith(link)
        assertEquals("Can't reach SnapEye.", (bad.ui.value as RemoteUi.Unpaired).error)
        assertNull(store.load())
        val ok = RemoteModel(store, { Fake() })
        ok.pairWith(link)
        assertNotNull(store.load())
        assertTrue(ok.ui.value is RemoteUi.Connected)
    }

    @Test fun `a nonsense link is explained`() = runBlocking {
        val m = RemoteModel(MemoryPairingStore(), { Fake() })
        m.pairWith("hello")
        assertTrue((m.ui.value as RemoteUi.Unpaired).error!!.contains("remote link"))
    }

    @Test fun `a remembered pairing reconnects at start`() {
        val m = RemoteModel(MemoryPairingStore(PairingLink.parse(link)), { Fake() })
        assertEquals("192.168.1.20:7878", (m.ui.value as RemoteUi.Connected).host)
    }

    @Test fun `pressing a button updates the buttons`() = runBlocking {
        val f = Fake()
        val m = RemoteModel(MemoryPairingStore(PairingLink.parse(link)), { f })
        m.refresh()
        assertEquals("Start recording", (m.ui.value as RemoteUi.Connected).state!!.controls[0].label)
        m.press("record")
        assertEquals(listOf("record"), f.pressed)
        assertEquals("Stop recording", (m.ui.value as RemoteUi.Connected).state!!.controls[0].label)
    }

    @Test fun `a host that forgot this phone sends the person back to pairing`() = runBlocking {
        val store = MemoryPairingStore(PairingLink.parse(link))
        val m = RemoteModel(store, { Fake(RemoteException("SnapEye doesn't know this phone. Please pair again.")) })
        m.refresh()
        assertTrue(m.ui.value is RemoteUi.Unpaired)
        assertNull(store.load())
    }

    @Test fun `a network blip keeps the pairing and shows the problem`() = runBlocking {
        val store = MemoryPairingStore(PairingLink.parse(link))
        val m = RemoteModel(store, { Fake(RemoteException("Can't reach SnapEye.")) })
        m.refresh()
        assertEquals("Can't reach SnapEye.", (m.ui.value as RemoteUi.Connected).error)
        assertNotNull(store.load())
    }
}
