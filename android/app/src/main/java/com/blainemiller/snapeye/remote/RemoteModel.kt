package com.blainemiller.snapeye.remote

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import org.json.JSONObject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import android.os.Build

sealed interface RemoteUi {
    data class Unpaired(val error: String? = null) : RemoteUi
    /** Waiting for the person at the computer to allow this phone; `number` is what both show. */
    data class Pairing(val number: String?) : RemoteUi
    data class Connected(
        val host: String, val state: RemoteState?, val busy: String? = null, val error: String? = null,
        val sample: Boolean = false, val unreachable: Boolean = false,
        /** Set when the computer refused to start what was pressed; each edition says it its own way (src/direct, src/play). */
        val refused: PaidFeatureRequired? = null,
    ) : RemoteUi
}

/** What the Studio looks like right now: small pictures, fetched apart from the state. */
class Pictures(val program: ByteArray? = null, val preview: ByteArray? = null, val scenes: Map<String, ByteArray> = emptyMap())

/** Holds what the remote screen shows. Plain Kotlin so it is tested without a device. */
/** Wide enough for a small monitor on a phone; about 20 KB a picture on the demo studio. */
private const val PICTURE_WIDTH = 320

/** How long the computer has to allow a phone. */
private const val PAIR_WAIT_MS = 60_000L

class RemoteModel(
    private val store: PairingStore,
    private val clientFor: (Paired) -> RemoteApi = { RemoteClient(it) },
    private val pairerFor: (PairingLink) -> Pairer = { LinkPairer(it) },
    private val pollMs: Long = 1500,
    /** How often the mixer's meters are read while there are any (about twice a second). */
    private val meterMs: Long = 500,
    /** How often the program picture is read, and all the scene thumbnails. */
    private val pictureMs: Long = 500,
    private val thumbnailMs: Long = 4000,
    private val clock: () -> Long = { System.nanoTime() / 1_000_000 },
    /** The name the computer shows when it asks. */
    private val phoneName: String = Build.MODEL ?: "Android",
    private val askMs: Long = 1000,
) {
    private var api: RemoteApi? = null
    private val _ui = MutableStateFlow<RemoteUi>(RemoteUi.Unpaired())
    val ui: StateFlow<RemoteUi> = _ui

    private val _pictures = MutableStateFlow(Pictures())
    val pictures: StateFlow<Pictures> = _pictures
    private var versions = HashMap<String, Long>()
    private var watchedAt: Long? = null
    private var thumbnailsAt: Long? = null

    private var paired: Paired? = null
    /** Counts pairing attempts, so a cancelled one cannot finish later. */
    private var attempt = 0

    init { store.load()?.let { open(it) } }

    private fun open(p: Paired) {
        paired = p
        api = clientFor(p)
        _ui.value = RemoteUi.Connected(p.computer.ifEmpty { p.hosts.firstOrNull().orEmpty() }, null)
    }

    /** A scanned or pasted code. Remembers the computer only once the person there allowed this phone. */
    suspend fun pairWith(text: String) {
        val link = PairingLink.parse(text)
        if (link == null) {
            _ui.value = RemoteUi.Unpaired(Say.t(if (PairingLink.isOldLink(text)) R.string.err_old_link else R.string.err_not_remote_link))
            return
        }
        val mine = ++attempt
        fun end(ui: RemoteUi) { if (mine == attempt) _ui.value = ui }
        _ui.value = RemoteUi.Pairing(null)
        try {
            val pairer = pairerFor(link)
            val ticket = pairer.start(phoneName)
            end(RemoteUi.Pairing(ticket.number))
            val until = clock() + PAIR_WAIT_MS
            while (mine == attempt) {
                when (val status = pairer.poll(ticket.ticket)) {
                    is PairStatus.Allowed -> {
                        if (mine != attempt) return
                        if (store.save(status.paired)) open(status.paired)
                        else _ui.value = RemoteUi.Unpaired(Say.t(R.string.err_cannot_keep))
                        return
                    }
                    PairStatus.Denied -> return end(RemoteUi.Unpaired(Say.t(R.string.err_denied)))
                    PairStatus.Pending -> Unit
                }
                if (clock() >= until) return end(RemoteUi.Unpaired(Say.t(R.string.err_pair_timeout)))
                delay(askMs)
            }
        } catch (e: RemoteException) {
            end(RemoteUi.Unpaired(e.message))
        } catch (e: CancellationException) {
            end(RemoteUi.Unpaired())
            throw e
        }
    }

    fun cancelPairing() { attempt++; _ui.value = RemoteUi.Unpaired() }

    /** The computer moved: look for it at the address it shows now. Its key still has to match. */
    fun useAddress(host: String) {
        val p = paired ?: return
        val h = host.trim().removePrefix("[").removeSuffix("]")
        if (!PairingLink.isLocalHost(h)) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(error = Say.t(R.string.err_address)) ?: it }
            return
        }
        val moved = p.copy(hosts = (listOf(h) + p.hosts).distinct().take(8))
        store.save(moved)
        dropPictures()
        open(moved)
    }

    /** A made-up studio to try the remote with no computer. Not remembered; "Forget" leaves it. */
    fun startSample() {
        dropPictures()
        api = SampleRemote()
        paired = null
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
        try { a.studio(request) } catch (e: PaidFeatureRequired) {
            showRefusal(e)
            return
        } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(error = e.message) ?: it }
            return
        }
        refresh()
    }

    /** A refused press stays on screen until it is dismissed, unlike an error banner. */
    private fun showRefusal(e: PaidFeatureRequired) {
        _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = null, refused = e) ?: it }
    }

    fun dismissRefusal() { _ui.update { (it as? RemoteUi.Connected)?.copy(refused = null) ?: it } }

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

    /** Forgets the computer, and asks it to forget this phone (if it can be reached). */
    suspend fun forget() {
        val a = api
        val real = paired != null
        drop()
        _ui.value = RemoteUi.Unpaired()
        if (real) try { a?.removeThisPhone() } catch (_: RemoteException) { }
    }

    private fun drop() {
        dropPictures()
        // The sample was never stored, and leaving it must not cost a real pairing.
        if (paired != null) store.clear()
        paired = null
        api = null
    }

    suspend fun press(id: String) {
        val a = api ?: return
        _ui.update { (it as? RemoteUi.Connected)?.copy(busy = id, error = null) ?: it }
        try { a.press(id) } catch (e: PaidFeatureRequired) {
            showRefusal(e)
            return
        } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = e.message) ?: it }
            return
        }
        refresh()
    }

    suspend fun pressComputer(id: String) {
        val a = api ?: return
        try { a.pressComputer(id) } catch (e: PaidFeatureRequired) {
            showRefusal(e)
            return
        } catch (e: RemoteException) {
            _ui.update { (it as? RemoteUi.Connected)?.copy(error = e.message) ?: it }
            return
        }
        refresh()
    }

    suspend fun refresh() {
        val a = api ?: return
        try {
            val s = a.state()
            _ui.update { (it as? RemoteUi.Connected)?.copy(state = s, busy = null, error = null, unreachable = false) ?: it }
        } catch (e: RemovedFromComputer) {
            if (api === a) { drop(); _ui.value = RemoteUi.Unpaired(e.message) }
        } catch (e: RemoteException) {
            val lost = e.message == Say.t(R.string.err_unreachable)
            _ui.update { (it as? RemoteUi.Connected)?.copy(busy = null, error = e.message, unreachable = lost) ?: it }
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
