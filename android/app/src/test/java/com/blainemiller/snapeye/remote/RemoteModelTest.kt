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
        override suspend fun state(): RemoteState {
            fail?.let { throw it }
            return RemoteState("SnapEye", if (recording) "Recording" else "Ready", recording,
                listOf(Control("record", if (recording) "Stop recording" else "Start recording", recording, false)))
        }
        override suspend fun press(id: String) { fail?.let { throw it }; pressed += id; recording = !recording }
    }
    private val paired = Paired("aa", "bb", "pin", listOf("192.168.1.20"), 8723, "Studio PC")

    @Test fun `a remembered pairing reconnects at start`() {
        val m = RemoteModel(MemoryPairingStore(paired), { Fake() })
        assertEquals("Studio PC", (m.ui.value as RemoteUi.Connected).host)
    }

    @Test fun `a nonsense code is explained`() = runBlocking {
        val m = RemoteModel(MemoryPairingStore(), { Fake() })
        m.pairWith("hello")
        assertTrue((m.ui.value as RemoteUi.Unpaired).error!!.contains("pairing code"))
    }

    @Test fun `pressing a button updates the buttons`() = runBlocking {
        val f = Fake()
        val m = RemoteModel(MemoryPairingStore(paired), { f })
        m.refresh()
        assertEquals("Start recording", (m.ui.value as RemoteUi.Connected).state!!.controls[0].label)
        m.press("record")
        assertEquals(listOf("record"), f.pressed)
        assertEquals("Stop recording", (m.ui.value as RemoteUi.Connected).state!!.controls[0].label)
    }

    @Test fun `a host that forgot this phone sends the person back to pairing`() = runBlocking {
        val store = MemoryPairingStore(paired)
        val m = RemoteModel(store, { Fake(RemovedFromComputer("This phone was removed on the computer. Pair it again.")) })
        m.refresh()
        assertTrue(m.ui.value is RemoteUi.Unpaired)
        assertNull(store.load())
    }

    @Test fun `a network blip keeps the pairing and shows the problem`() = runBlocking {
        val store = MemoryPairingStore(paired)
        val m = RemoteModel(store, { Fake(RemoteException("Can't reach SnapEye.")) })
        m.refresh()
        assertEquals("Can't reach SnapEye.", (m.ui.value as RemoteUi.Connected).error)
        assertNotNull(store.load())
    }

    @Test fun `a new address is tried with the same key and secret`() {
        val store = MemoryPairingStore(paired)
        var used: Paired? = null
        val m = RemoteModel(store, { used = it; Fake() })
        m.useAddress("203.0.113.5")
        assertTrue((m.ui.value as RemoteUi.Connected).error != null)
        m.useAddress(" 192.168.1.77 ")
        assertEquals(listOf("192.168.1.77", "192.168.1.20"), used!!.hosts)
        assertEquals("pin", store.load()!!.pin)
    }
}
