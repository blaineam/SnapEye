package com.blainemiller.snapeye.ui

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

/** Every word the app shows is a resource, and every resource is in all nine languages. */
class StringsTest {
    private val res = File("src/main/res")
    private val languages = listOf("de", "es", "fr", "it", "ja", "ko", "pt-rBR", "b+zh+Hans")

    private fun read(dir: String): Map<String, List<String>> {
        val root = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(File(res, "$dir/strings.xml")).documentElement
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
        val english = read("values")
        assertTrue(english.size > 150)
        for (l in languages) {
            val other = read("values-$l")
            assertEquals(l, english.keys, other.keys)
            for ((name, args) in english) assertEquals("$l $name", args, other[name])
        }
    }

    @Test fun noScreenHasItsWordsWrittenInTheCode() {
        val literal = Regex("""\b(Text|Page|Rationale)\(\s*"[^"$]*[A-Za-z]{3,}[^"]*"""")
        val found = File("src/main/java/com/blainemiller/snapeye").walk().filter { it.extension == "kt" }.flatMap { f ->
            literal.findAll(f.readText()).map { "${f.name}: ${it.value}" }
        }.filterNot { it.contains("SnapEye \${") }.toList()
        assertEquals(emptyList<String>(), found)
    }
}
