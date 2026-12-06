package com.blainemiller.snapeye.code

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import java.io.ByteArrayOutputStream
import java.util.Base64
import java.util.zip.Deflater
import java.util.zip.DataFormatException
import java.util.zip.Inflater
import org.json.JSONException
import org.json.JSONObject

/** A WebRTC session description: `type` is "offer" or "answer". */
data class Description(val type: String, val sdp: String)

class SnapCodeException(message: String) : Exception(message)

/**
 * The phone-camera connection code of `docs/app/phone.js`: JSON `{t, s}`, raw deflate, URL-safe
 * base64 without padding, prefixed "1" (compressed) or "0" (plain). Browser, Windows app and this
 * app read each other's codes; `web-tests/fixtures/codes.json` keeps them honest.
 */
object SnapCode {
    fun encode(d: Description): String {
        val raw = JSONObject().put("t", d.type).put("s", d.sdp).toString().toByteArray(Charsets.UTF_8)
        val packed = deflate(raw)
        val (prefix, bytes) = if (packed.size < raw.size) "1" to packed else "0" to raw
        return prefix + Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
    }

    fun decode(code: String): Description {
        val text = code.trim().replace(Regex("\\s+"), "")
        val m = Regex("([01])([A-Za-z0-9_-]+)$").find(text)
            ?: throw SnapCodeException(Say.t(R.string.err_code_not_snapeye))
        val damaged = SnapCodeException(Say.t(R.string.err_code_damaged))
        try {
            var bytes = Base64.getUrlDecoder().decode(m.groupValues[2])
            if (m.groupValues[1] == "1") bytes = inflate(bytes)
            val o = JSONObject(String(bytes, Charsets.UTF_8))
            val t = o.optString("t")
            val s = o.optString("s")
            if (t.isEmpty() || s.isEmpty()) throw damaged
            return Description(t, s)
        } catch (e: IllegalArgumentException) { throw damaged }
        catch (e: DataFormatException) { throw damaged }
        catch (e: JSONException) { throw damaged }
    }

    /** The code part of a camera link (`...#o=CODE`) or a bare code. */
    fun fromLink(text: String): String =
        Regex("[#&]o=([^&\\s]+)").find(text)?.groupValues?.get(1)?.let { java.net.URLDecoder.decode(it, "UTF-8") } ?: text

    private fun deflate(raw: ByteArray): ByteArray {
        val d = Deflater(Deflater.DEFAULT_COMPRESSION, true)
        d.setInput(raw); d.finish()
        val out = ByteArrayOutputStream()
        val buf = ByteArray(4096)
        while (!d.finished()) out.write(buf, 0, d.deflate(buf))
        d.end()
        return out.toByteArray()
    }

    private fun inflate(packed: ByteArray): ByteArray {
        val i = Inflater(true)
        i.setInput(packed)
        val out = ByteArrayOutputStream()
        val buf = ByteArray(4096)
        try {
            while (!i.finished()) {
                val n = i.inflate(buf)
                if (n == 0 && (i.needsInput() || i.needsDictionary())) throw DataFormatException("truncated")
                out.write(buf, 0, n)
                if (out.size() > 1 shl 20) throw DataFormatException("too large")
            }
        } finally { i.end() }
        return out.toByteArray()
    }
}
