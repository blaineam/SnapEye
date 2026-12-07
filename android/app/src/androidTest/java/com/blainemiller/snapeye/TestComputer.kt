package com.blainemiller.snapeye

import java.net.InetSocketAddress
import java.net.Socket

/**
 * The CI runner's test computer (android/tools/studio-control.py): ask it for a pairing code, or to
 * remove this phone. A bare socket on purpose: the app permits no unencrypted HTTP, tests included.
 */
class TestComputer(private val control: Int) {
    fun ask(command: String): String = Socket().use { s ->
        s.connect(InetSocketAddress("10.0.2.2", control), 5000)
        s.soTimeout = 10_000
        s.getOutputStream().write("$command\n".toByteArray())
        s.getInputStream().bufferedReader().readLine().orEmpty()
    }

    /** A fresh pairing code. The computer listens on its own loopback, which an emulator calls 10.0.2.2. */
    fun code(): String {
        val line = ask("code")
        check(line.startsWith("LINK=")) { line }
        return line.removePrefix("LINK=").replace("h=127.0.0.1", "h=10.0.2.2")
    }
}
