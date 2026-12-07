package com.blainemiller.snapeye.remote

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The parts of design/STUDIO-PROTOCOL.md the control surface reads, and the requests it sends. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class StudioStateTest {
    private val server = MockWebServer()

    @After fun stop() = server.shutdown()

    private val state = """{"title":"Show","status":"Program: WIDE","live":true,
      "controls":[{"id":"take","label":"Take","primary":true,"disabled":true},{"id":"preview:wide","label":"WIDE"}],
      "options":[{"id":"gain:mic","type":"range","value":-3,"min":-60,"max":12},{"id":"transition","type":"select","value":"fade"}],
      "items":[{"kind":"scene","id":"wide","name":"Wide"},{"kind":"scene","id":"host","name":"Host"},
        {"kind":"channel","id":"mic","name":"Mic","peak_db":-12.5,"hold_db":-8,"mute":true},{"kind":"bus","id":"main","name":"Main","peak_db":null},
        {"kind":"titles","gallery":[{"id":"t1","name":"Name","on":true,"show":{"press":"design_show","arg":{"id":"t1"}},"hide":{"press":"design_hide","arg":{"id":"t1"}}},
          {"id":"p","name":"Preset","add":{"press":"design_add","arg":{"preset":"p"}}},{"id":"none","name":"Nothing to press"}]}],
      "preview":{"program":"wide","preview":"host"}}"""

    @Test fun `scenes carry their program and preview marks`() {
        val s = RemoteState.parse(JSONObject(state))
        assertEquals(listOf("wide" to "p", "host" to "v"), s.scenes.map { it.id to if (it.program) "p" else if (it.preview) "v" else "" })
        assertTrue(s.controls.first().disabled)
        assertTrue(s.hasMeters)
        assertEquals(-12.5, s.channels.single().peakDb!!, 0.0)
        assertEquals(null, s.buses.single().peakDb)
        assertEquals(-3.0, s.faderFor(s.channels.single())!!.value!!, 0.0)
        assertEquals(null, s.faderFor(s.buses.single()))
        // Only what is in the project; shipped designs ("add") are not listed on the phone.
        assertEquals(listOf("t1"), s.titleEntries.map { it.id })
        assertEquals("design_hide", s.titleEntries.single().hide!!.id)
        assertEquals("t1", s.titleEntries.single().show!!.arg!!.getString("id"))
    }

    @Test fun `a plain remote without items still lists its scenes and titles`() {
        val s = RemoteState.parse(JSONObject("""{"controls":[{"id":"preview:a","label":"A","active":true},{"id":"title:x","label":"Title: X"}]}"""))
        assertEquals(listOf("a"), s.scenes.map { it.id })
        assertTrue(s.scenes.single().program)
        assertEquals("title:x", s.titleEntries.single().show!!.id)
    }

    @Test fun `an open studio is read at its own door, with the computer's buttons beside it`() {
        val computer = """{"title":"SnapEye","controls":[{"id":"screen","label":"Take a screenshot"}]}"""
        server.enqueue(MockResponse().setBody("""{"ok":true,"state":{"title":"Studio","controls":[{"id":"take","label":"Take"}],"items":[{"kind":"channel","id":"mic","peak_db":-9}]}}"""))
        server.enqueue(MockResponse().setBody(computer))
        server.enqueue(MockResponse().setBody("""{"ok":true}"""))
        server.enqueue(MockResponse().setBody("""{"ok":true}"""))
        server.enqueue(MockResponse().setResponseCode(422).setBody("""{"ok":false,"error":"Studio isn't open on the computer."}"""))
        server.enqueue(MockResponse().setBody(computer))
        server.enqueue(MockResponse().setBody("""{"ok":true}"""))
        val client = RemoteClient(server.url("/").toString().removeSuffix("/"), "tok")
        runBlocking {
            val s = client.state()
            assertEquals("Studio", s.title)
            assertEquals(listOf("screen"), s.computer.map { it.id })
            client.press("take")
            client.pressComputer("screen")
            val closed = client.state()
            assertEquals("SnapEye", closed.title)
            assertTrue(closed.computer.isEmpty())
            client.press("screen")
        }
        val asked = List(server.requestCount) { server.takeRequest() }
        assertEquals(
            listOf("/api/studio", "/api/state", "/api/studio", "/api/press", "/api/studio", "/api/state", "/api/press"),
            asked.map { it.path },
        )
        assertTrue(JSONObject(asked[0].body.readUtf8()).getBoolean("slim"))
        assertEquals("take", JSONObject(asked[2].body.readUtf8()).getString("id"))
    }

    @Test fun `cues, the recording and thumbnail versions are read`() {
        val s = RemoteState.parse(JSONObject("""{"items":[{"kind":"cue","id":"a","name":"Open","next":true},{"kind":"cue","id":"b","name":"Chat","current":true},
            {"kind":"recording","phase":"recording","elapsed_us":65000000},{"kind":"thumbnails","versions":{"wide":4}}]}"""))
        assertEquals("Chat", s.cues.single { it.current }.name)
        assertEquals("Open", s.cues.single { it.next }.name)
        assertEquals(65_000_000L, s.recording!!.elapsedUs)
        assertEquals(4L, s.thumbnailVersions["wide"])
    }

    @Test fun `pictures are fetched for a studio and thumbnails only when they change`() {
        var version = 1L
        val asked = mutableListOf<String>()
        val api = object : RemoteApi {
            override suspend fun pair() {}
            override suspend fun press(id: String) {}
            override suspend fun offer(id: String) = ""
            override suspend fun sendAnswer(id: String, code: String) {}
            override suspend fun state() = RemoteState("S", "", false, emptyList(), listOf(Item("scene", "wide", "Wide", preview = true), Item("thumbnails", "", "", versions = mapOf("wide" to version))))
            override suspend fun picture(which: String, width: Int): ByteArray { asked += "$which $width"; return which.toByteArray() }
            override suspend fun watchThumbnails(scenes: List<String>) { asked += "watch $scenes" }
            override suspend fun thumbnail(id: String): ByteArray { asked += "thumb $id"; return "t$version".toByteArray() }
        }
        var now = 0L
        val model = RemoteModel(MemoryPairingStore(PairingLink("http://127.0.0.1", "t")), { api }, thumbnailMs = 4000, clock = { now })
        runBlocking {
            model.refresh(); model.refreshPictures()
            assertEquals(listOf("program 320", "watch [wide]", "thumb wide"), asked)
            assertEquals("t1", String(model.pictures.value.scenes.getValue("wide")))
            assertEquals("t1", String(model.pictures.value.preview!!))
            asked.clear(); now = 4500; model.refreshPictures()
            assertEquals(listOf("program 320"), asked)      // unchanged: not fetched again, watch still fresh
            version = 2; model.refresh(); asked.clear(); now = 9000; model.refreshPictures()
            assertEquals(listOf("program 320", "watch [wide]", "thumb wide"), asked)
        }
        model.forget()
        assertTrue(model.pictures.value.scenes.isEmpty())
    }

    @Test fun `mute and fader go to the studio door with the header`() {
        server.enqueue(MockResponse().setBody("""{"ok":true}"""))
        server.enqueue(MockResponse().setResponseCode(422).setBody("""{"ok":false,"error":"no such channel"}"""))
        val client = RemoteClient(server.url("/").toString().removeSuffix("/"), "tok")
        runBlocking {
            client.studio(JSONObject().put("op", "set_option").put("id", "gain:mic").put("value", -6))
            val sent = server.takeRequest()
            assertEquals("/api/studio", sent.path)
            assertEquals("1", sent.getHeader("X-SnapEye"))
            assertEquals("snapeye_remote=tok", sent.getHeader("Cookie"))
            assertEquals("set_option", JSONObject(sent.body.readUtf8()).getString("op"))
            val failed = runCatching { client.studio(JSONObject().put("op", "press").put("id", "mute:zz")) }.exceptionOrNull()
            assertEquals("no such channel", failed?.message)
        }
    }
}
