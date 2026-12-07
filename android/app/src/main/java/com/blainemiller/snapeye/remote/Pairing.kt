package com.blainemiller.snapeye.remote

import android.annotation.SuppressLint
import java.net.InetAddress
import java.net.Socket
import java.net.URI
import java.net.URLDecoder
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.HostnameVerifier
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.SSLSocketFactory
import javax.net.ssl.X509TrustManager
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/**
 * What the computer's "Pair a phone" code holds:
 * `snapeye://pair?v=2&h=<address>[&h=…]&p=<port>&k=<pin>&c=<code>`.
 */
data class PairingLink(val hosts: List<String>, val port: Int, val pin: String, val code: String) {
    companion object {
        private val PIN = Regex("[A-Za-z0-9_-]{43}")
        private val CODE = Regex("[0-9a-fA-F]{32}")

        fun parse(text: String): PairingLink? {
            val uri = try { URI(text.trim()) } catch (_: Exception) { return null }
            if (uri.scheme != "snapeye" || uri.host != "pair") return null
            val query = uri.rawQuery?.split('&')?.mapNotNull {
                val i = it.indexOf('=')
                if (i < 1) null else it.substring(0, i) to runCatching { URLDecoder.decode(it.substring(i + 1), "UTF-8") }.getOrDefault("")
            } ?: return null
            fun one(k: String) = query.filter { it.first == k }.singleOrNull()?.second
            if (one("v") != "2") return null
            val hosts = query.filter { it.first == "h" }.map { it.second }.filter { isLocalHost(it) }.distinct().take(8)
            val port = one("p")?.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            val pin = one("k")?.takeIf { PIN.matches(it) } ?: return null
            val code = one("c")?.takeIf { CODE.matches(it) } ?: return null
            return if (hosts.isEmpty()) null else PairingLink(hosts, port, pin, code)
        }

        /** The link an older SnapEye showed; it spoke unencrypted and is no longer used. */
        fun isOldLink(text: String): Boolean = text.trim().let { it.startsWith("http://") && Regex("[?&]t=").containsMatchIn(it) }

        /** A computer on the home network (or a private overlay network); never a public address or name. */
        fun isLocalHost(host: String): Boolean {
            val h = host.lowercase()
            if (h.isEmpty() || h.length > 253) return false
            if (h.contains(':')) {
                return h.all { it in "0123456789abcdef:" } && (h == "::1" || h.startsWith("fd") || h.startsWith("fc") || h.startsWith("fe80:"))
            }
            if (!h.all { it in 'a'..'z' || it in '0'..'9' || it == '.' || it == '-' }) return false
            val parts = h.split('.')
            if (parts.all { p -> p.isNotEmpty() && p.all { it.isDigit() } }) {
                val p = parts.map { it.toIntOrNull() ?: return false }
                if (p.size != 4 || p.any { it !in 0..255 }) return false
                return p[0] == 10 || p[0] == 127 || (p[0] == 192 && p[1] == 168) || (p[0] == 172 && p[1] in 16..31) ||
                    (p[0] == 169 && p[1] == 254) || (p[0] == 100 && p[1] in 64..127)
            }
            return parts.size == 1 || h.endsWith(".local")
        }
    }
}

/** A computer this phone is paired with: its key's pin, where to find it, and this phone's own secret. */
data class Paired(
    val device: String, val secret: String, val pin: String,
    val hosts: List<String>, val port: Int, val computer: String,
) {
    fun toJson(): String = JSONObject().put("device", device).put("secret", secret).put("pin", pin)
        .put("hosts", JSONArray(hosts)).put("port", port).put("computer", computer).toString()

    /** Never the secret: this class can end up in a log line. */
    override fun toString() = "Paired($computer, $hosts, $port)"

    companion object {
        fun fromJson(text: String): Paired? = try {
            val o = JSONObject(text)
            val a = o.getJSONArray("hosts")
            Paired(
                o.getString("device"), o.getString("secret"), o.getString("pin"),
                (0 until a.length()).map { a.getString(it) }, o.getInt("port"), o.optString("computer"),
            )
        } catch (_: JSONException) { null }
    }
}

/** The computer showed a different key than the one in its code. */
class PinMismatch : CertificateException("the key does not match")

/**
 * TLS that trusts one key and nothing else. The computer's certificate is self-signed and its address
 * changes, so names, dates and chains mean nothing: only the SHA-256 of the leaf's public key does,
 * and it is checked inside the handshake, before a byte of a request leaves the phone.
 */
class PinnedTls(private val pin: String) {
    val socketFactory: SSLSocketFactory
    val hostnameVerifier = HostnameVerifier { _, session ->
        val leaf = runCatching { session.peerCertificates.firstOrNull() as? X509Certificate }.getOrNull()
        leaf != null && matches(leaf)
    }

    init {
        @SuppressLint("CustomX509TrustManager")
        val trust = object : X509TrustManager {
            override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
                val leaf = chain?.firstOrNull() ?: throw PinMismatch()
                if (!matches(leaf)) throw PinMismatch()
            }
            override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) = throw CertificateException("not a server")
            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }
        val context = SSLContext.getInstance("TLSv1.3")
        context.init(null, arrayOf(trust), null)
        socketFactory = Only13(context.socketFactory)
    }

    private fun matches(leaf: X509Certificate) = MessageDigest.isEqual(pinOf(leaf.publicKey.encoded).toByteArray(), pin.toByteArray())

    private class Only13(private val inner: SSLSocketFactory) : SSLSocketFactory() {
        private fun only(s: Socket): Socket = s.also {
            (it as SSLSocket).enabledProtocols = arrayOf("TLSv1.3")
            // A limit on the handshake itself: some stacks apply the request's timeout only afterwards,
            // and something that accepts a connection and stays silent must not hold it for ever.
            it.soTimeout = HANDSHAKE_MS
        }
        override fun getDefaultCipherSuites(): Array<String> = inner.defaultCipherSuites
        override fun getSupportedCipherSuites(): Array<String> = inner.supportedCipherSuites
        override fun createSocket(): Socket = only(inner.createSocket())
        override fun createSocket(s: Socket?, host: String?, port: Int, autoClose: Boolean): Socket = only(inner.createSocket(s, host, port, autoClose))
        override fun createSocket(host: String?, port: Int): Socket = only(inner.createSocket(host, port))
        override fun createSocket(host: String?, port: Int, localHost: InetAddress?, localPort: Int): Socket = only(inner.createSocket(host, port, localHost, localPort))
        override fun createSocket(host: InetAddress?, port: Int): Socket = only(inner.createSocket(host, port))
        override fun createSocket(address: InetAddress?, port: Int, localAddress: InetAddress?, localPort: Int): Socket =
            only(inner.createSocket(address, port, localAddress, localPort))
    }

    companion object {
        private const val HANDSHAKE_MS = 6000

        /** base64url, no padding, of SHA-256 over the key's SubjectPublicKeyInfo DER. */
        fun pinOf(spki: ByteArray): String =
            java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(MessageDigest.getInstance("SHA-256").digest(spki))
    }
}
