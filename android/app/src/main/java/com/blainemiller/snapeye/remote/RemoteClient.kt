package com.blainemiller.snapeye.remote

import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject

class RemoteException(message: String) : Exception(message)

data class Control(val id: String, val label: String, val active: Boolean, val primary: Boolean)

data class RemoteState(val title: String, val status: String, val live: Boolean, val controls: List<Control>)

/** The link SnapEye shows as a QR code: `http://<lan address>:<port>/?t=<token>`. */
data class PairingLink(val base: String, val token: String) {
    companion object {
        fun parse(text: String): PairingLink? {
            val uri = try { URI(text.trim()) } catch (_: Exception) { return null }
            if (uri.scheme != "http" || uri.host == null) return null
            if (!isPrivateHost(uri.host)) return null
            val token = uri.rawQuery?.split('&')?.firstOrNull { it.startsWith("t=") }?.substring(2)
                ?.takeIf { it.isNotEmpty() && it.all { c -> c.isLetterOrDigit() || c == '-' || c == '_' } }
                ?: return null
            val port = if (uri.port > 0) ":${uri.port}" else ""
            return PairingLink("http://${uri.host}$port", token)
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
interface RemoteApi {
    suspend fun pair()
    suspend fun state(): RemoteState
    suspend fun press(id: String)
}

class RemoteClient(private val base: String, private val token: String) : RemoteApi {
    private val cookie = "snapeye_remote=$token"

    /** Opens the pairing link once, the way a browser would, so the host knows this device. */
    override suspend fun pair() {
        call("GET", "/?t=$token", null, followRedirects = false, withCookie = false) { code, _ ->
            if (code != 303 && code != 200) throw RemoteException("That link isn't from this SnapEye. Scan the code in SnapEye's settings again.")
        }
    }

    override suspend fun state(): RemoteState = call("GET", "/api/state", null) { code, body ->
        check(code, body)
        try {
            val o = JSONObject(body)
            val arr = o.optJSONArray("controls")
            val controls = (0 until (arr?.length() ?: 0)).map {
                val c = arr!!.getJSONObject(it)
                Control(c.getString("id"), c.optString("label", c.getString("id")), c.optBoolean("active"), c.optBoolean("primary"))
            }
            RemoteState(o.optString("title", "SnapEye"), o.optString("status"), o.optBoolean("live"), controls)
        } catch (_: JSONException) { throw RemoteException("SnapEye sent something this app doesn't understand.") }
    }

    override suspend fun press(id: String) {
        val body = JSONObject().put("id", id).toString()
        call("POST", "/api/press", body) { code, text ->
            if (code == 422) {
                val reason = try { JSONObject(text).optString("error") } catch (_: JSONException) { "" }
                throw RemoteException(reason.ifEmpty { "SnapEye couldn't do that." })
            }
            check(code, text)
        }
    }

    private fun check(code: Int, body: String) {
        when (code) {
            200 -> Unit
            401 -> throw RemoteException("SnapEye doesn't know this phone. Please pair again.")
            else -> throw RemoteException("SnapEye answered $code${if (body.isNotBlank()) ": ${body.take(80)}" else ""}.")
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
            throw RemoteException("Can't reach SnapEye. Check that the phone and the computer are on the same network.")
        } finally { conn.disconnect() }
    }
}
