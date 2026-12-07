package com.blainemiller.snapeye

import android.content.Context
import android.security.NetworkSecurityPolicy
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.remote.KeystorePairingStore
import com.blainemiller.snapeye.remote.Paired
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

/** On a device: the pairing is sealed by the Android Keystore, and nothing may speak unencrypted. */
class PairingStorageTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val prefs = context.getSharedPreferences("remote", Context.MODE_PRIVATE)

    @Test fun thePairingIsKeptEncrypted() {
        prefs.edit().clear().putString("base", "http://192.168.1.2").putString("token", "old-token").commit()
        val store = KeystorePairingStore(context)
        assertNull("the old unencrypted token is dropped", prefs.getString("token", null))
        val paired = Paired("de71ce00", "a-very-secret-value", "pin", listOf("192.168.1.20"), 8723, "Studio PC")
        assertEquals(true, store.save(paired))
        assertEquals(paired, KeystorePairingStore(context).load())
        assertFalse(prefs.all.toString().contains("a-very-secret-value"))
        assertFalse(prefs.all.toString().contains("192.168.1.20"))
        store.clear()
        assertNull(store.load())
    }

    @Test fun cleartextIsNotPermittedAnywhere() {
        assertFalse(NetworkSecurityPolicy.getInstance().isCleartextTrafficPermitted)
    }
}
