package com.blainemiller.snapeye.remote

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

interface PairingStore {
    fun load(): Paired?
    /** False when the phone could not keep it safely; then nothing was written. */
    fun save(paired: Paired): Boolean
    fun clear()
}

class MemoryPairingStore(private var paired: Paired? = null) : PairingStore {
    override fun load() = paired
    override fun save(paired: Paired): Boolean { this.paired = paired; return true }
    override fun clear() { paired = null }
}

/**
 * The pairing, encrypted with a key that lives in the Android Keystore and cannot leave this phone.
 * The app takes no part in backup or device transfer, so the ciphertext stays here too.
 */
class KeystorePairingStore(context: Context) : PairingStore {
    private val prefs = context.getSharedPreferences("remote", Context.MODE_PRIVATE)

    init {
        // The unencrypted token of the first protocol is of no use any more.
        if (prefs.contains("token")) prefs.edit().remove("token").remove("base").apply()
    }

    override fun load(): Paired? = prefs.getString(SEALED, null)?.let { text ->
        runCatching {
            val bytes = Base64.decode(text, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(AES)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, IV))
            Paired.fromJson(String(cipher.doFinal(bytes, IV, bytes.size - IV)))
        }.getOrNull()
    }

    override fun save(paired: Paired): Boolean = runCatching {
        val cipher = Cipher.getInstance(AES)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val sealed = cipher.iv + cipher.doFinal(paired.toJson().toByteArray())
        prefs.edit().putString(SEALED, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
    }.isSuccess

    override fun clear() { prefs.edit().clear().apply() }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256).build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).apply { init(spec) }.generateKey()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "snapeye-remote"
        const val AES = "AES/GCM/NoPadding"
        const val SEALED = "sealed"
        const val IV = 12
    }
}
