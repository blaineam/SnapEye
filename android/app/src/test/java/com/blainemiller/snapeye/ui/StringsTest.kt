package com.blainemiller.snapeye.ui

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

/** Every word the app shows is a resource, and every resource is in all nine languages. */
class StringsTest {
    private val languages = listOf("de", "es", "fr", "it", "ja", "ko", "pt-rBR", "b+zh+Hans")

    /** The words both editions share, and those of the direct and the Google Play edition (checked whichever is built). */
    private val files = listOf("src/main/res" to "strings.xml", "src/direct/res" to "strings_direct.xml", "src/play/res" to "strings_play.xml")

    private fun read(file: File): Map<String, List<String>> {
        val root = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file).documentElement
        val out = HashMap<String, List<String>>()
        val nodes = root.childNodes
        for (i in 0 until nodes.length) {
            val e = nodes.item(i) as? Element ?: continue
            if (e.getAttribute("translatable") == "false") continue
            out[e.getAttribute("name")] = Regex("%(\\d\\$)?[.0-9]*[sdf]").findAll(e.textContent).map { it.value }.toSet().sorted()
        }
        return out
    }

    @Test fun everyLanguageHasEveryStringWithTheSamePlaceholders() {
        for ((res, name) in files) {
            val english = read(File(res, "values/$name"))
            assertTrue(res, english.size > if (res == "src/main/res") 150 else 0)
            for (l in languages) {
                val other = read(File(res, "values-$l/$name"))
                assertEquals("$res $l", english.keys, other.keys)
                for ((id, args) in english) assertEquals("$l $id", args, other[id])
            }
        }
    }

    @Test fun thePaidWordsAreInTheDirectEditionOnly() {
        val paid = Regex("^(plan_|paywall|lock_|funding_)")
        val names = files.associate { (res, name) -> res to read(File(res, "values/$name")).keys.filter { paid.containsMatchIn(it) } }
        assertEquals(emptyList<String>(), names["src/main/res"]!! + names["src/play/res"]!!)
        assertTrue(names["src/direct/res"]!!.size > 20)
    }

    @Test fun noScreenHasItsWordsWrittenInTheCode() {
        val literal = Regex("""\b(Text|Page|Rationale)\(\s*"[^"$]*[A-Za-z]{3,}[^"]*"""")
        val found = listOf("main", "direct", "play").asSequence().flatMap { File("src/$it/java/com/blainemiller/snapeye").walk() }.filter { it.extension == "kt" }.flatMap { f ->
            literal.findAll(f.readText()).map { "${f.name}: ${it.value}" }
        }.filterNot { it.contains("SnapEye \${") }.toList()
        assertEquals(emptyList<String>(), found)
    }
}
