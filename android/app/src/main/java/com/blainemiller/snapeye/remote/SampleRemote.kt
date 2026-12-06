package com.blainemiller.snapeye.remote

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import kotlin.math.sin
import org.json.JSONObject

/**
 * A made-up production the Remote tab can drive without any computer, so a person who has only a phone (or a
 * store reviewer) sees what the remote does. It follows the same state and the same presses as a real SnapEye
 * (design/STUDIO-PROTOCOL.md), and is always shown as a sample. Nothing here touches the network.
 */
class SampleRemote(private val clock: () -> Long = System::currentTimeMillis) : RemoteApi {
    private data class Scene(val id: String, val nameRes: Int)
    private data class Chan(val id: String, val nameRes: Int, val base: Double, val rate: Double)
    private data class Title(val id: String, val nameRes: Int)

    private val scenes = listOf(
        Scene("host", R.string.sample_scene_host), Scene("wide", R.string.sample_scene_wide), Scene("two-up", R.string.sample_scene_two_up),
        Scene("pip", R.string.sample_scene_pip), Scene("screen", R.string.sample_scene_screen), Scene("clip", R.string.sample_scene_clip),
        Scene("card", R.string.sample_scene_card),
    )
    private val channels = listOf(
        Chan("host-mic", R.string.sample_ch_host, -14.0, 610.0), Chan("guest-mic", R.string.sample_ch_guest, -19.0, 830.0),
        Chan("music", R.string.sample_ch_music, -26.0, 1300.0), Chan("clip-sound", R.string.sample_ch_clip, -33.0, 970.0),
    )
    private val titles = listOf(Title("name-host", R.string.sample_title_host), Title("name-guest", R.string.sample_title_guest), Title("coming-up", R.string.sample_title_next))

    private var program = "two-up"
    private var preview = "host"
    private var recording = true
    private val muted = mutableSetOf<String>()
    private val gain = channels.associate { it.id to 0.0 }.toMutableMap()
    private val titlesOn = mutableSetOf<String>()

    private fun sceneName(id: String) = scenes.firstOrNull { it.id == id }?.let { Say.t(it.nameRes) } ?: id

    override suspend fun pair() {}

    override suspend fun state(): RemoteState = snapshot()

    @Synchronized private fun snapshot(): RemoteState {
        val t = clock().toDouble()
        val controls = buildList {
            add(Control("take", Say.t(R.string.sample_take, sceneName(preview)), false, true))
            for (s in scenes) add(Control("preview:${s.id}", Say.t(s.nameRes), s.id == program, false))
            for (x in titles) add(Control("title:${x.id}", Say.t(x.nameRes), x.id in titlesOn, false))
            add(Control("title_off", Say.t(R.string.sample_titles_out), false, false))
            add(Control("record", Say.t(if (recording) R.string.sample_stop_recording else R.string.sample_start_recording), recording, false))
        }
        val items = buildList {
            for (s in scenes) add(Item("scene", s.id, Say.t(s.nameRes), program = s.id == program, preview = s.id == preview))
            for ((i, c) in channels.withIndex()) {
                val level = if (c.id in muted) -90.0 else (c.base + 7 * sin(t / c.rate + i) + 3 * sin(t / (c.rate / 3.7))).coerceAtMost(-1.0)
                add(Item("channel", c.id, Say.t(c.nameRes), peakDb = level, holdDb = level + 4, mute = c.id in muted))
            }
            add(Item("titles", "titles", Say.t(R.string.sample_titles), gallery = titles.map {
                GalleryEntry(it.id, Say.t(it.nameRes), "title", it.id in titlesOn, Press("title:${it.id}"), Press("title_off"))
            }))
        }
        val options = channels.map { Option("gain:${it.id}", Say.t(it.nameRes), "range", gain.getValue(it.id), -60.0, 12.0) }
        return RemoteState(
            Say.t(R.string.sample_title), Say.t(R.string.status_program_preview, sceneName(program), sceneName(preview)), recording,
            controls, items, options, program, preview,
        )
    }

    override suspend fun press(id: String) = apply(id)

    @Synchronized private fun apply(id: String) {
        when {
            id == "take" -> { val p = program; program = preview; preview = p }
            id.startsWith("preview:") -> scenes.firstOrNull { it.id == id.removePrefix("preview:") }?.let { preview = it.id }
                ?: throw RemoteException(Say.t(R.string.err_cannot_do))
            id.startsWith("title:") -> { titlesOn.clear(); titlesOn.add(id.removePrefix("title:")) }
            id == "title_off" -> titlesOn.clear()
            id == "record" -> recording = !recording
            id.startsWith("mute:") -> channels.firstOrNull { it.id == id.removePrefix("mute:") }?.let { if (!muted.add(it.id)) muted.remove(it.id) }
                ?: throw RemoteException(Say.t(R.string.err_cannot_do))
            else -> throw RemoteException(Say.t(R.string.err_cannot_do))
        }
    }

    override suspend fun studio(request: JSONObject) {
        when (request.optString("op")) {
            "press" -> press(request.optString("id"))
            "set_option" -> {
                val id = request.optString("id").removePrefix("gain:")
                if (id !in gain) throw RemoteException(Say.t(R.string.err_cannot_do))
                synchronized(this) { gain[id] = request.optDouble("value", 0.0).coerceIn(-60.0, 12.0) }
            }
            else -> throw RemoteException(Say.t(R.string.err_cannot_do))
        }
    }

    override suspend fun offer(id: String): String = throw RemoteException(Say.t(R.string.err_sample_only))
    override suspend fun sendAnswer(id: String, code: String) = throw RemoteException(Say.t(R.string.err_sample_only))
}
