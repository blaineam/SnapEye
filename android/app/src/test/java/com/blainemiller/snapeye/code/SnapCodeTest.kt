package com.blainemiller.snapeye.code

import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** The connection-code format of docs/app/phone.js, proven against the shared golden vectors. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class SnapCodeTest {
    // web-tests/fixtures/codes.json is the single copy; the browser tests read the same file.
    private fun golden(): List<Triple<String, String, Description>> {
        val file = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "web-tests/fixtures/codes.json") }
            .first { it.exists() }
        val cases = JSONObject(file.readText()).getJSONArray("cases")
        return (0 until cases.length()).map {
            val c = cases.getJSONObject(it)
            val d = c.getJSONObject("description")
            Triple(c.getString("name"), c.getString("code"), Description(d.getString("type"), d.getString("sdp")))
        }
    }

    @Test fun `codes made by the browser client decode here`() {
        val cases = golden()
        assertTrue(cases.size >= 3)
        for ((name, code, want) in cases) assertEquals(name, want, SnapCode.decode(code))
    }

    @Test fun `what we encode decodes again, with a pasted line break`() {
        val sdp = "v=0\r\n" + "a=candidate:1 1 udp 2122260223 192.168.1.20 54321 typ host\r\n".repeat(20) + "a=x:\u00e9\u4e2d\r\n"
        val d = Description("answer", sdp)
        val code = SnapCode.encode(d)
        assertTrue(Regex("^[01][A-Za-z0-9_-]+$").matches(code))
        assertTrue("smaller than the description", code.length < sdp.length)
        assertEquals(d, SnapCode.decode(code))
        assertEquals(d, SnapCode.decode("  ${code.take(20)}\n${code.drop(20)}  "))
    }

    @Test fun `a link around the code is accepted`() {
        val d = Description("offer", "v=0\r\n")
        assertEquals(d, SnapCode.decode("https://blaineam.github.io/SnapEye/app/camera/#o=${SnapCode.encode(d)}"))
    }

    @Test fun `broken codes say so in plain words`() {
        for (bad in listOf("", "1AAAA", "0e30")) {
            try { SnapCode.decode(bad); fail("accepted $bad") } catch (e: SnapCodeException) {
                assertTrue(e.message, e.message!!.contains("SnapEye code") || e.message!!.contains("damaged"))
            }
        }
    }

    /** CI runs the browser decoder over this file (web-tests/golden.test.mjs, SNAPEYE_KOTLIN_CODES). */
    @Test fun `write the codes this encoder makes for the browser to check`() {
        val sdp = "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\n" + "a=candidate:1 1 udp 2122260223 192.168.1.20 54321 typ host\r\n".repeat(6) + "a=ice-ufrag:ab\u00e9\r\n"
        val cases = listOf(Description("offer", sdp), Description("answer", sdp), Description("answer", "v=0\r\n"))
        val arr = org.json.JSONArray()
        cases.forEachIndexed { i, d ->
            arr.put(JSONObject().put("name", "kotlin-$i").put("code", SnapCode.encode(d))
                .put("description", JSONObject().put("type", d.type).put("sdp", d.sdp)))
        }
        val out = File(System.getProperty("snapeye.goldenOut") ?: "build/golden/kotlin-codes.json")
        out.parentFile?.mkdirs()
        out.writeText(JSONObject().put("cases", arr).toString())
        assertTrue(out.length() > 0)
    }
}
