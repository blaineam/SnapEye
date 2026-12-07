package com.blainemiller.snapeye.remote

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject

class RemoteException(message: String) : Exception(message)

data class Control(val id: String, val label: String, val active: Boolean, val primary: Boolean, val disabled: Boolean = false)

/** One press of the Studio protocol: an id, and an optional object of arguments. */
data class Press(val id: String, val arg: JSONObject? = null)

/** A title (or other graphic) in the Studio's one list; `on` says whether it is on screen now. */
data class GalleryEntry(val id: String, val name: String, val kind: String, val on: Boolean, val show: Press?, val hide: Press?)

/** An entry of the state's `items`: a scene, a mixer channel or bus, or the titles list. */
data class Item(
    val kind: String, val id: String, val name: String,
    val program: Boolean = false, val preview: Boolean = false,
    val peakDb: Double? = null, val holdDb: Double? = null, val mute: Boolean = false,
    val gallery: List<GalleryEntry> = emptyList(),
    /** A cue of the rundown: the one that is on, and the one `go` runs. */
    val current: Boolean = false, val next: Boolean = false,
    /** The recording: `idle`, `recording`, …; and how long, when the Studio says. */
    val phase: String = "", val elapsedUs: Long? = null,
    /** Thumbnails: a number per picture that changes when the picture does. */
    val versions: Map<String, Long> = emptyMap(),
)

/** A setting of the Studio (design/STUDIO-PROTOCOL.md): `gain:<channel>` is a fader, in dB. */
data class Option(val id: String, val label: String, val type: String, val value: Double?, val min: Double?, val max: Double?)

data class RemoteState(
    val title: String, val status: String, val live: Boolean, val controls: List<Control>,
    val items: List<Item> = emptyList(), val options: List<Option> = emptyList(),
    val program: String? = null, val previewScene: String? = null,
    /** The computer's own buttons, shown beside Studio while Studio is open. */
    val computer: List<Control> = emptyList(),
) {
    val channels get() = items.filter { it.kind == "channel" }
    val buses get() = items.filter { it.kind == "bus" }
    val hasMeters get() = items.any { it.peakDb != null }
    /** A SnapEye Studio (it has scenes of its own), as against a computer's few plain buttons. */
    val isStudio get() = items.any { it.kind == "scene" }
    val cues get() = items.filter { it.kind == "cue" }
    val recording get() = items.firstOrNull { it.kind == "recording" }
    val thumbnailVersions get() = items.firstOrNull { it.kind == "thumbnails" }?.versions.orEmpty()

    /** The scenes to switch between: the Studio's scene items, or else the `preview:<scene>` buttons. */
    val scenes: List<Item>
        get() {
            val fromItems = items.filter { it.kind == "scene" }.map {
                it.copy(
                    program = it.program || it.id == program,
                    preview = it.preview || (it.id == previewScene && it.id != program),
                )
            }
            if (fromItems.isNotEmpty()) return fromItems
            return controls.filter { it.id.startsWith("preview:") }.map { Item("scene", it.id.removePrefix("preview:"), it.label, program = it.active) }
        }

    /** The press that puts a scene in the preview. */
    fun previewControl(scene: String): String = "preview:$scene"

    /** Designed titles, from the Studio's titles list, or else the `title:<graphic>` buttons. */
    val titleEntries: List<GalleryEntry>
        get() {
            val gallery = items.firstOrNull { it.kind == "titles" }?.gallery.orEmpty().filter { it.show != null || it.hide != null }
            if (gallery.isNotEmpty()) return gallery
            return controls.filter { it.id.startsWith("title:") }.map { GalleryEntry(it.id, it.label, "title", it.active, Press(it.id), null) }
        }

    fun faderFor(item: Item): Option? =
        options.firstOrNull { it.id == (if (item.kind == "bus") "busgain:${item.id}" else "gain:${item.id}") && it.type == "range" }

    companion object {
        fun parse(o: JSONObject): RemoteState {
            val arr = o.optJSONArray("controls")
            val controls = (0 until (arr?.length() ?: 0)).map {
                val c = arr!!.getJSONObject(it)
                Control(c.getString("id"), c.optString("label", c.getString("id")), c.optBoolean("active"), c.optBoolean("primary"), c.optBoolean("disabled"))
            }
            val items = o.optJSONArray("items").objects().mapNotNull { parseItem(it) }
            val options = o.optJSONArray("options").objects().mapNotNull { parseOption(it) }
            val pv = o.optJSONObject("preview")
            return RemoteState(
                o.optString("title", "SnapEye"), o.optString("status"), o.optBoolean("live"), controls, items, options,
                pv?.optString("program")?.ifEmpty { null }, pv?.optString("preview")?.ifEmpty { null },
            )
        }
    }
}

private fun org.json.JSONArray?.objects(): List<JSONObject> = (0 until (this?.length() ?: 0)).mapNotNull { this!!.optJSONObject(it) }

private fun parseItem(o: JSONObject): Item? {
    val kind = o.optString("kind")
    val id = o.optString("id")
    if (kind.isEmpty()) return null
    val peak = if (o.has("peak_db") && !o.isNull("peak_db")) o.optDouble("peak_db") else null
    val hold = if (o.has("hold_db") && !o.isNull("hold_db")) o.optDouble("hold_db") else null
    val gallery = o.optJSONArray("gallery").objects().mapNotNull { g ->
        val gid = g.optString("id")
        if (gid.isEmpty()) null else GalleryEntry(
            gid, g.optString("name", gid), g.optString("type"), g.optBoolean("on"),
            pressOf(g.opt("show")), pressOf(g.opt("hide")),
        )
    }
    val versions = o.optJSONObject("versions")?.let { v -> v.keys().asSequence().associateWith { v.optLong(it) } }.orEmpty()
    return Item(
        kind, id, o.optString("name", id), o.optBoolean("program"), o.optBoolean("preview"), peak, hold, o.optBoolean("mute"), gallery,
        o.optBoolean("current"), o.optBoolean("next"), o.optString("phase"),
        if (o.has("elapsed_us") && !o.isNull("elapsed_us")) o.optLong("elapsed_us") else null, versions,
    )
}

private fun pressOf(v: Any?): Press? = when (v) {
    is String -> Press(v)
    is JSONObject -> v.optString("press").ifEmpty { null }?.let { Press(it, v.optJSONObject("arg")) }
    else -> null
}

private fun parseOption(o: JSONObject): Option? {
    val id = o.optString("id")
    if (id.isEmpty()) return null
    val type = o.optString("type")
    fun num(k: String) = if (o.has(k) && !o.isNull(k) && o.opt(k) is Number) o.getDouble(k) else null
    return Option(id, o.optString("label", id), type, num("value"), num("min"), num("max"))
}

/** The link SnapEye shows as a QR code: `http://<lan address>:<port>/?t=<token>`. */
data class PairingLink(val base: String, val token: String, val session: String? = null) {
    companion object {
        fun parse(text: String): PairingLink? {
            val uri = try { URI(text.trim()) } catch (_: Exception) { return null }
            if (uri.scheme != "http" || uri.host == null) return null
            if (!isPrivateHost(uri.host)) return null
            val token = uri.rawQuery?.split('&')?.firstOrNull { it.startsWith("t=") }?.substring(2)
                ?.takeIf { it.isNotEmpty() && it.all { c -> c.isLetterOrDigit() || c == '-' || c == '_' } }
                ?: return null
            val port = if (uri.port > 0) ":${uri.port}" else ""
            // `s=<id>` names an offer waiting in the computer's mailbox (/api/signal), for hands-free connecting.
            val session = uri.rawQuery?.split('&')?.firstOrNull { it.startsWith("s=") }?.substring(2)
                ?.takeIf { it.isNotEmpty() && it.all { c -> c.isLetterOrDigit() } }
            return PairingLink("http://${uri.host}$port", token, session)
        }

        /** The remote only ever lives on the home network; refuse anything else (and a lookalike). */
        fun isPrivateHost(host: String): Boolean {
            val h = host.lowercase()
            if (h == "localhost" || h.endsWith(".local")) return true
            val p = h.split('.').map { it.toIntOrNull() ?: return false }
            if (p.size != 4 || p.any { it !in 0..255 }) return false
            return p[0] == 10 || p[0] == 127 || (p[0] == 192 && p[1] == 168) ||
                (p[0] == 172 && p[1] in 16..31) || (p[0] == 169 && p[1] == 254)
        }
    }
}

/** Talks to `snapeye-remote`: `GET /api/state`, `POST /api/press` with `X-SnapEye: 1`, cookie auth. */
interface SignalApi {
    suspend fun offer(id: String): String
    suspend fun sendAnswer(id: String, code: String)
}

interface RemoteApi : SignalApi {
    suspend fun pair()
    suspend fun state(): RemoteState
    suspend fun press(id: String)
    /** One of the computer's own buttons, outside Studio. */
    suspend fun pressComputer(id: String) = press(id)
    /** `{"op":"press","id":..,"arg":..}` or `{"op":"set_option","id":..,"value":..}` (design/STUDIO-PROTOCOL.md). */
    suspend fun studio(request: JSONObject) {}
    /** A small JPEG of what is on the `program` or in the `preview`; null when there is none. */
    suspend fun picture(which: String, width: Int): ByteArray? = null
    /** Asks the Studio to keep thumbnails of these scenes for a while (asked again to keep them). */
    suspend fun watchThumbnails(scenes: List<String>) {}
    /** The newest thumbnail of a scene, as a picture file; null when there is none yet. */
    suspend fun thumbnail(id: String): ByteArray? = null
}

class RemoteClient(private val base: String, private val token: String) : RemoteApi {
    private val cookie = "snapeye_remote=$token"

    /** Opens the pairing link once, the way a browser would, so the host knows this device. */
    override suspend fun pair() {
        call("GET", "/?t=$token", null, followRedirects = false, withCookie = false) { code, _ ->
            if (code != 303 && code != 200) throw RemoteException(Say.t(R.string.err_link_not_from))
        }
    }

    /** True while the computer's Studio answers; the state's buttons are then pressed at /api/studio. */
    @Volatile private var studioOpen = false

    /**
     * A computer has two doors: `/api/state` is its own buttons (screenshot, record), and Studio answers at
     * `/api/studio`, only while it is open. Studio is asked for its slim state, the live part only
     * (design/STUDIO-PROTOCOL.md, "Slim state and catalogs"); the catalogs it leaves out are shipped title
     * designs, fonts and layouts, none of which the phone shows. The computer's own buttons come with it.
     */
    override suspend fun state(): RemoteState {
        val studio = slimState()
        studioOpen = studio != null
        val own = fullState()
        return studio?.copy(computer = own.controls) ?: own
    }

    private suspend fun slimState(): RemoteState? = call("POST", "/api/studio", """{"op":"state","slim":true}""") { code, body ->
        if (code == 404 || code == 422) return@call null
        check(code, body)
        try { RemoteState.parse(JSONObject(body).getJSONObject("state")) }
        catch (_: JSONException) { throw RemoteException(Say.t(R.string.err_not_understood)) }
    }

    private suspend fun fullState(): RemoteState = call("GET", "/api/state", null) { code, body ->
        check(code, body)
        try { RemoteState.parse(JSONObject(body)) } catch (_: JSONException) { throw RemoteException(Say.t(R.string.err_not_understood)) }
    }

    override suspend fun press(id: String) {
        if (studioOpen) studio(JSONObject().put("op", "press").put("id", id)) else pressComputer(id)
    }

    override suspend fun pressComputer(id: String) {
        val body = JSONObject().put("id", id).toString()
        call("POST", "/api/press", body) { code, text ->
            if (code == 422) {
                val reason = try { JSONObject(text).optString("error") } catch (_: JSONException) { "" }
                throw RemoteException(reason.ifEmpty { Say.t(R.string.err_cannot_do) })
            }
            check(code, text)
        }
    }

    /** A request in Studio's protocol (`POST /api/studio`): a press with arguments, or a setting. */
    override suspend fun studio(request: JSONObject) {
        call("POST", "/api/studio", JSONObject(request.toString()).put("slim", true).toString()) { code, text ->
            if (code == 422) {
                val reason = try { JSONObject(text).optString("error") } catch (_: JSONException) { "" }
                throw RemoteException(reason.ifEmpty { Say.t(R.string.err_cannot_do) })
            }
            check(code, text)
        }
    }

    override suspend fun picture(which: String, width: Int): ByteArray? =
        image(JSONObject().put("op", "picture").put("which", which).put("w", width), "picture")

    override suspend fun thumbnail(id: String): ByteArray? =
        // JPEG is far smaller; an older computer ignores the wish and sends PNG, which decodes the same way.
        image(JSONObject().put("op", "thumbnail").put("id", id).put("format", "jpeg").put("w", 160), "thumbnail")

    override suspend fun watchThumbnails(scenes: List<String>) {
        val arg = JSONObject().put("client", "android-remote").put("scenes", org.json.JSONArray(scenes)).put("max_w", 160).put("fps", 1)
        studio(JSONObject().put("op", "press").put("id", "thumbnails_watch").put("arg", arg))
    }

    /** Pictures travel as data URIs; a host without them (or a closed Studio) just has none. */
    private suspend fun image(request: JSONObject, key: String): ByteArray? = call("POST", "/api/studio", request.toString()) { code, body ->
        if (code == 404 || code == 422) return@call null
        check(code, body)
        runCatching {
            val o = JSONObject(body)
            if (o.isNull(key)) null else java.util.Base64.getDecoder().decode(o.getString(key).substringAfter("base64,"))
        }.getOrNull()
    }

    /** The computer's offer code waiting in its mailbox. */
    override suspend fun offer(id: String): String = call("GET", "/api/signal/offer/$id", null) { code, body ->
        mailboxCheck(code, body)
        try { JSONObject(body).getString("offer") } catch (_: JSONException) { throw RemoteException(Say.t(R.string.err_not_understood)) }
    }

    /** Hands the answer back so the computer picks it up by itself. */
    override suspend fun sendAnswer(id: String, code: String) {
        call("POST", "/api/signal/answer/$id", JSONObject().put("answer", code).toString()) { c, body -> mailboxCheck(c, body) }
    }

    private fun mailboxCheck(code: Int, body: String) {
        if (code == 200) return
        val reason = try { JSONObject(body).optString("error") } catch (_: JSONException) { "" }
        if (code == 401) check(code, body)
        throw RemoteException(reason.ifEmpty { Say.t(R.string.err_answered, code) })
    }

    private fun check(code: Int, body: String) {
        when (code) {
            200 -> Unit
            401 -> throw RemoteException(Say.t(R.string.err_pair_again))
            else -> throw RemoteException(Say.t(R.string.err_answered, code) + if (body.isNotBlank()) " ${body.take(80)}" else "")
        }
    }

    private suspend fun <T> call(
        method: String, path: String, body: String?,
        followRedirects: Boolean = true, withCookie: Boolean = true, read: (Int, String) -> T,
    ): T = withContext(Dispatchers.IO) {
        val conn = URL(base + path).openConnection() as HttpURLConnection
        try {
            conn.requestMethod = method
            conn.instanceFollowRedirects = followRedirects
            conn.connectTimeout = 4000
            conn.readTimeout = 6000
            if (withCookie) conn.setRequestProperty("Cookie", cookie)
            if (body != null) {
                conn.doOutput = true
                conn.setRequestProperty("X-SnapEye", "1")
                conn.setRequestProperty("Content-Type", "application/json")
                conn.outputStream.use { it.write(body.toByteArray()) }
            }
            val code = conn.responseCode
            val stream = if (code >= 400) conn.errorStream else conn.inputStream
            read(code, stream?.bufferedReader()?.use { it.readText() }.orEmpty())
        } catch (e: IOException) {
            throw RemoteException(Say.t(R.string.err_unreachable))
        } finally { conn.disconnect() }
    }
}
