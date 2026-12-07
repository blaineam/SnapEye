package com.blainemiller.snapeye.remote

import android.content.Context
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import org.json.JSONObject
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
    data class Connected(val host: String, val state: RemoteState?, val busy: String? = null, val error: String? = null, val sample: Boolean = false) : RemoteUi
}

/** What the Studio looks like right now: small pictures, fetched apart from the state. */
class Pictures(val program: ByteArray? = null, val preview: ByteArray? = null, val scenes: Map<String, ByteArray> = emptyMap())

/** Holds what the remote screen shows. Plain Kotlin so it is tested without a device. */
/** Wide enough for a small monitor on a phone; about 20 KB a picture on the demo studio. */
private const val PICTURE_WIDTH = 320

class RemoteModel(
    private val store: PairingStore,
    private val clientFor: (PairingLink) -> RemoteApi = { RemoteClient(it.base, it.token) },
    private val pollMs: Long = 1500,
    /** How often the mixer's meters are read while there are any (about twice a second). */
    private val meterMs: Long = 500,
    /** How often the program picture is read, and all the scene thumbnails. */
    private val pictureMs: Long = 500,
    private val thumbnailMs: Long = 4000,
    private val clock: () -> Long = { System.nanoTime() / 1_000_000 },
) {
    private var api: RemoteApi? = null
    private val _ui = MutableStateFlow<RemoteUi>(RemoteUi.Unpaired())
    val ui: StateFlow<RemoteUi> = _ui

    private val _pictures = MutableStateFlow(Pictures())
    val pictures: StateFlow<Pictures> = _pictures
    private var versions = HashMap<String, Long>()
    private var watchedAt: Long? = null
    private var thumbnailsAt: Long? = null

    init { store.load()?.let { open(it) } }

    private fun open(link: PairingLink) {
        api = clientFor(link)
        _ui.value = RemoteUi.Connected(link.base.removePrefix("http://"), null)
    }

    /** A scanned or pasted link. Pairs with the host and remembers it only when that worked. */
    suspend fun pairWith(text: String) {
        val link = PairingLink.parse(text)
        if (link == null) {
            _ui.value = RemoteUi.Unpaired(Say.t(R.string.err_not_remote_link))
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

    /** A made-up studio to try the remote with no computer. Not remembered; "Forget" leaves it. */
    fun startSample() {
        dropPictures()
        api = SampleRemote()
        _ui.value = RemoteUi.Connected("sample", null, sample = true)
    }

    /** A press with arguments (or any id the Studio knows that is not one of the state's buttons). */
    suspend fun studioPress(id: String, arg: JSONObject? = null) {
        val req = JSONObject().put("op", "press").put("id", id)
        if (arg != null) req.put("arg", arg)
        send(req)
    }

    /** Changes a Studio setting, such as a fader (`gain:<channel>`, in dB). */
    suspend fun setOption(id: String, value: Double) = send(JSONObject().put("op", "set_option").put("id", id).put("value", value))

    private suspend fun send(request: JSONObject) {
        val a = api ?: return
        try { a.studio(request) } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(error = e.message) ?: it }
            return
        }
        refresh()
    }

    private fun dropPictures() {
        versions.clear(); watchedAt = null; thumbnailsAt = null
        _pictures.value = Pictures()
    }

    /** One round of pictures: program and preview each time, changed scene thumbnails now and then. */
    suspend fun refreshPictures() {
        val a = api ?: return
        val s = (_ui.value as? RemoteUi.Connected)?.state ?: return
        if (!s.isStudio) return
        try {
            val program = a.picture("program", PICTURE_WIDTH)
            val ids = s.scenes.map { it.id }
            val now = clock()
            // The Studio forgets a watcher after 10 s, so ask again every 5.
            if (watchedAt.let { it == null || now - it >= 5000 }) { a.watchThumbnails(ids); watchedAt = now }
            val scenes = HashMap(_pictures.value.scenes)
            // The preview monitor shows the preview scene's own thumbnail (what it would put on air), kept
            // fresh every round; the computer then renders no second picture for the phone.
            val next = s.scenes.firstOrNull { it.preview }?.id
            val all = thumbnailsAt.let { it == null || now - it >= thumbnailMs }
            val newest = s.thumbnailVersions
            for (id in ids) {
                if (!all && id != next) continue
                val v = newest[id] ?: continue
                if (versions[id] == v && id in scenes) continue
                a.thumbnail(id)?.let { scenes[id] = it; versions[id] = v }
            }
            // Versions arrive with the next state, so the first round may have had none yet.
            if (all && newest.isNotEmpty()) thumbnailsAt = now
            if (api === a) _pictures.value = Pictures(program, next?.let { scenes[it] }, scenes)
        } catch (_: RemoteException) {
            // The state loop reports what is wrong; the last pictures stay.
        }
    }

    /** Keeps the pictures current while the screen is visible. */
    suspend fun runPictures() {
        try { while (true) { refreshPictures(); delay(pictureMs) } } catch (_: CancellationException) { }
    }

    fun forget() { dropPictures(); store.clear(); api = null; _ui.value = RemoteUi.Unpaired() }

    suspend fun press(id: String) {
        val a = api ?: return
        _ui.update { (it as? RemoteUi.Connected)?.copy(busy = id, error = null) ?: it }
        try { a.press(id) } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = e.message) ?: it }
            return
        }
        refresh()
    }

    suspend fun pressComputer(id: String) {
        val a = api ?: return
        try { a.pressComputer(id) } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(error = e.message) ?: it }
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
            val unknown = e.message == Say.t(R.string.err_pair_again)
            if (unknown) { store.clear(); api = null; _ui.value = RemoteUi.Unpaired(e.message) }
            else _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = e.message) ?: it }
        }
    }

    /** Keeps the screen current while it is visible; cancelled when it goes away. */
    suspend fun run() {
        try {
            while (true) {
                refresh()
                delay(if ((_ui.value as? RemoteUi.Connected)?.state?.hasMeters == true) meterMs else pollMs)
            }
        } catch (_: CancellationException) { }
    }
}
