package com.blainemiller.snapeye.remote

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import java.io.IOException
import java.net.URL
import javax.net.ssl.HttpsURLConnection
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject

class Reply(val code: Int, val body: String, val retryAfter: Int?)

/**
 * The one way to the computer: HTTPS with its pinned key, no redirects, kept-alive connections.
 * The addresses from its code are tried in order, and the one that answers is tried first next time.
 */
class Door(hosts: List<String>, private val port: Int, pin: String) {
    private val tls = PinnedTls(pin)
    @Volatile private var hosts = hosts

    suspend fun send(method: String, path: String, body: String?, authorization: String? = null): Reply = withContext(Dispatchers.IO) {
        var wrongKey = false
        for (host in hosts) {
            val conn = URL("https", if (host.contains(':')) "[$host]" else host, port, path).openConnection() as HttpsURLConnection
            var sent = false
            try {
                conn.sslSocketFactory = tls.socketFactory
                conn.hostnameVerifier = tls.hostnameVerifier
                conn.instanceFollowRedirects = false
                conn.requestMethod = method
                conn.connectTimeout = 3000
                conn.readTimeout = 6000
                authorization?.let { conn.setRequestProperty("Authorization", it) }
                val bytes = body?.toByteArray()
                if (bytes != null) {
                    conn.doOutput = true
                    conn.setRequestProperty("Content-Type", "application/json")
                    // A Content-Length, and no silent second try that would press a button twice.
                    conn.setFixedLengthStreamingMode(bytes.size)
                }
                conn.connect()
                sent = true
                if (bytes != null) conn.outputStream.use { it.write(bytes) }
                val code = conn.responseCode
                val stream = if (code >= 400) conn.errorStream else conn.inputStream
                // Read to the end and leave the connection open, so the next request reuses it.
                val text = stream?.bufferedReader()?.use { it.readText() }.orEmpty()
                if (host != hosts.first()) hosts = listOf(host) + (hosts - host)
                return@withContext Reply(code, text, conn.getHeaderField("Retry-After")?.toIntOrNull())
            } catch (e: IOException) {
                conn.disconnect()
                if (generateSequence<Throwable>(e) { it.cause }.take(8).any { it is PinMismatch }) wrongKey = true
                // Once a button press may have arrived, do not send it to another address.
                else if (sent && method != "GET") break
            }
        }
        throw RemoteException(Say.t(if (wrongKey) R.string.err_not_this_computer else R.string.err_unreachable))
    }
}

/** What pairing is doing: the number to compare, then the answer. */
sealed interface PairStatus {
    data object Pending : PairStatus
    data object Denied : PairStatus
    data class Allowed(val paired: Paired) : PairStatus
}

class PairTicket(val ticket: String, val number: String)

interface Pairer {
    suspend fun start(name: String): PairTicket
    suspend fun poll(ticket: String): PairStatus
}

/** `POST /pair {code, name}`, then `GET /pair/<ticket>` until the person at the computer answers. */
class LinkPairer(private val link: PairingLink) : Pairer {
    private val door = Door(link.hosts, link.port, link.pin)

    override suspend fun start(name: String): PairTicket {
        val reply = door.send("POST", "/pair", JSONObject().put("code", link.code).put("name", name.take(40)).toString())
        when (reply.code) {
            200 -> Unit
            401 -> throw RemoteException(Say.t(R.string.err_code_expired))
            409 -> throw RemoteException(Say.t(R.string.err_pair_waiting))
            429 -> throw RemoteException(Say.t(R.string.err_busy_wait))
            else -> throw RemoteException(Say.t(R.string.err_answered, reply.code))
        }
        val o = json(reply)
        val ticket = o.optString("ticket")
        val number = o.optString("number")
        if (!ticket.matches(Regex("[0-9a-fA-F]{8,128}")) || number.isEmpty()) throw RemoteException(Say.t(R.string.err_not_understood))
        return PairTicket(ticket, number.take(8))
    }

    override suspend fun poll(ticket: String): PairStatus {
        val reply = door.send("GET", "/pair/$ticket", null)
        when (reply.code) {
            200 -> Unit
            401 -> throw RemoteException(Say.t(R.string.err_code_expired))
            429 -> return PairStatus.Pending
            else -> throw RemoteException(Say.t(R.string.err_answered, reply.code))
        }
        val o = json(reply)
        return when (o.optString("status")) {
            "pending" -> PairStatus.Pending
            "denied" -> PairStatus.Denied
            "allowed" -> {
                val device = o.optString("device")
                val secret = o.optString("secret")
                val hex = Regex("[0-9a-fA-F]{8,128}")
                if (!device.matches(hex) || !secret.matches(hex)) throw RemoteException(Say.t(R.string.err_not_understood))
                PairStatus.Allowed(Paired(device, secret, link.pin, link.hosts, link.port, o.optString("computer").take(60)))
            }
            else -> throw RemoteException(Say.t(R.string.err_not_understood))
        }
    }

    private fun json(reply: Reply): JSONObject =
        try { JSONObject(reply.body) } catch (_: JSONException) { throw RemoteException(Say.t(R.string.err_not_understood)) }
}
