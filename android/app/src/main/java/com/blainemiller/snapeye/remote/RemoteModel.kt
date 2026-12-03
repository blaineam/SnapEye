package com.blainemiller.snapeye.remote

import android.content.Context
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update

interface PairingStore {
    fun load(): PairingLink?
    fun save(link: PairingLink)
    fun clear()
}

class MemoryPairingStore(private var link: PairingLink? = null) : PairingStore {
    override fun load() = link
    override fun save(link: PairingLink) { this.link = link }
    override fun clear() { link = null }
}

/** The token lets anyone on the network press the buttons, so it stays in this app's private storage. */
class PrefsPairingStore(context: Context) : PairingStore {
    private val prefs = context.getSharedPreferences("remote", Context.MODE_PRIVATE)
    override fun load(): PairingLink? {
        val base = prefs.getString("base", null) ?: return null
        val token = prefs.getString("token", null) ?: return null
        return PairingLink(base, token)
    }
    override fun save(link: PairingLink) { prefs.edit().putString("base", link.base).putString("token", link.token).apply() }
    override fun clear() { prefs.edit().clear().apply() }
}

sealed interface RemoteUi {
    data class Unpaired(val error: String? = null) : RemoteUi
    data class Connected(val host: String, val state: RemoteState?, val busy: String? = null, val error: String? = null) : RemoteUi
}

/** Holds what the remote screen shows. Plain Kotlin so it is tested without a device. */
class RemoteModel(
    private val store: PairingStore,
    private val clientFor: (PairingLink) -> RemoteApi = { RemoteClient(it.base, it.token) },
    private val pollMs: Long = 1500,
) {
    private var api: RemoteApi? = null
    private val _ui = MutableStateFlow<RemoteUi>(RemoteUi.Unpaired())
    val ui: StateFlow<RemoteUi> = _ui

    init { store.load()?.let { open(it) } }

    private fun open(link: PairingLink) {
        api = clientFor(link)
        _ui.value = RemoteUi.Connected(link.base.removePrefix("http://"), null)
    }

    /** A scanned or pasted link. Pairs with the host and remembers it only when that worked. */
    suspend fun pairWith(text: String) {
        val link = PairingLink.parse(text)
        if (link == null) {
            _ui.value = RemoteUi.Unpaired("That isn't a SnapEye remote link. Scan the code in SnapEye's settings, or paste the link under it.")
            return
        }
        val client = clientFor(link)
        try {
            client.pair()
            client.state()
        } catch (e: RemoteException) {
            _ui.value = RemoteUi.Unpaired(e.message)
            return
        }
        store.save(link)
        open(link)
    }

    fun forget() { store.clear(); api = null; _ui.value = RemoteUi.Unpaired() }

    suspend fun press(id: String) {
        val a = api ?: return
        _ui.update { (it as? RemoteUi.Connected)?.copy(busy = id, error = null) ?: it }
        try { a.press(id) } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = e.message) ?: it }
            return
        }
        refresh()
    }

    suspend fun refresh() {
        val a = api ?: return
        try {
            val s = a.state()
            _ui.update { (it as? RemoteUi.Connected)?.copy(state = s, busy = null, error = null) ?: it }
        } catch (e: RemoteException) {
            val unknown = e.message?.contains("pair again") == true
            if (unknown) { store.clear(); api = null; _ui.value = RemoteUi.Unpaired(e.message) }
            else _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = e.message) ?: it }
        }
    }

    /** Keeps the screen current while it is visible; cancelled when it goes away. */
    suspend fun run() {
        try { while (true) { refresh(); delay(pollMs) } } catch (_: CancellationException) { }
    }
}
