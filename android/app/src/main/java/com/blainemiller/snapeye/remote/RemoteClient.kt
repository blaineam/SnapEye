package com.blainemiller.snapeye.remote

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import org.json.JSONException
import org.json.JSONObject

open class RemoteException(message: String) : Exception(message)

/**
 * The computer's Studio refused a press that needs the paid plan (`code: paid_feature`, design/studio-paid.md).
 * `feature` is `recording` or `live`; `plan` is what the computer holds (`free`, `expired`, …).
 */
class PaidFeatureRequired(message: String, val feature: String, val plan: String) : RemoteException(message)

/**
 * What the computer's Studio says about its plan (the `entitlement` state item). The computer holds the plan
 * and the engine there decides; this phone only shows it. `enforced` is false until the computer's app has
 * spoken, and then nothing is drawn locked.
 */
data class Plan(
    val plan: String, val paid: Boolean, val source: String?, val expiresAt: Long?, val locked: List<String>, val enforced: Boolean,
) {
    fun locks(feature: String) = enforced && feature in locked
    /** Free preview: the plan is not running (free or expired). */
    val preview get() = enforced && !paid
}

/** The refusal body of the engine, or null when [text] is some other answer. */
fun paidFeatureRefusal(text: String): PaidFeatureRequired? = try {
    val o = JSONObject(text)
    if (o.optString("code") == "paid_feature") PaidFeatureRequired(o.optString("error"), o.optString("feature"), o.optString("plan")) else null
} catch (_: JSONException) { null }

/** The computer no longer knows this phone: the pairing is of no more use. */
class RemovedFromComputer(message: String) : RemoteException(message)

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
    /** The computer's plan; null from a computer that does not say (an older one, or its own plain buttons). */
    val plan: Plan? = null,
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
                plan = o.optJSONArray("items").objects().firstOrNull { it.optString("kind") == "entitlement" }?.let { parsePlan(it) },
            )
        }
    }
}

private fun org.json.JSONArray?.objects(): List<JSONObject> = (0 until (this?.length() ?: 0)).mapNotNull { this!!.optJSONObject(it) }

internal fun parsePlan(o: JSONObject): Plan? {
    val plan = o.optString("plan")
    if (plan.isEmpty()) return null
    val locked = o.optJSONArray("locked")
    return Plan(
        plan, o.optBoolean("paid"), o.optString("source").ifEmpty { null },
        if (o.has("expires_at") && !o.isNull("expires_at")) o.optLong("expires_at") else null,
        (0 until (locked?.length() ?: 0)).map { locked!!.optString(it) }, o.optBoolean("enforced"),
    )
}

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

/** Talks to a paired computer over pinned TLS: `GET /api/state`, `POST /api/press`, `POST /api/studio`. */
interface RemoteApi {
    suspend fun state(): RemoteState
    suspend fun press(id: String)
    /** One of the computer's own buttons, outside Studio. */
    suspend fun pressComputer(id: String) = press(id)
    /** `{"op":"press","id":..,"arg":..}` or `{"op":"set_option","id":..,"value":..}` (design/STUDIO-PROTOCOL.md). */
    suspend fun studio(request: JSONObject) {}
    /** A small JPEG of what is on the `program`; null when there is none. */
    suspend fun picture(which: String, width: Int): ByteArray? = null
    /** Asks the Studio to keep thumbnails of these scenes for a while (asked again to keep them). */
    suspend fun watchThumbnails(scenes: List<String>) {}
    /** The newest thumbnail of a scene, as a picture file; null when there is none yet. */
    suspend fun thumbnail(id: String): ByteArray? = null
    /** Asks the computer to remove this phone. */
    suspend fun removeThisPhone() {}
}

class RemoteClient(private val paired: Paired) : RemoteApi {
    private val door = Door(paired.hosts, paired.port, paired.pin)
    private val authorization = "SnapEye ${paired.device}.${paired.secret}"

    override suspend fun removeThisPhone() {
        call("DELETE", "/api/device", null) { code, text -> if (code != 204) check(code, text) }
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
                paidFeatureRefusal(text)?.let { throw it }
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
                paidFeatureRefusal(text)?.let { throw it }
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
        image(JSONObject().put("op", "thumbnail").put("id", id).put("format", "jpeg").put("w", 320), "thumbnail")

    override suspend fun watchThumbnails(scenes: List<String>) {
        val arg = JSONObject().put("client", "android-remote").put("scenes", org.json.JSONArray(scenes)).put("max_w", 320).put("fps", 1)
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

    private fun check(code: Int, body: String) {
        when (code) {
            200 -> Unit
            401 -> throw RemovedFromComputer(Say.t(R.string.err_pair_again))
            429 -> throw RemoteException(Say.t(R.string.err_busy_wait))
            else -> throw RemoteException(Say.t(R.string.err_answered, code) + if (body.isNotBlank()) " ${body.take(80)}" else "")
        }
    }

    private suspend fun <T> call(method: String, path: String, body: String?, read: (Int, String) -> T): T {
        val reply = door.send(method, path, body, authorization)
        return read(reply.code, reply.body)
    }
}
