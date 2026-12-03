package com.blainemiller.snapeye.capture

import java.time.LocalDateTime
import java.util.Locale

/** File names match the Windows app and the browser client: "SnapEye 2026-12-02 at 14.03.09.png". */
object Names {
    fun file(at: LocalDateTime, ext: String): String =
        String.format(Locale.ROOT, "SnapEye %04d-%02d-%02d at %02d.%02d.%02d.%s",
            at.year, at.monthValue, at.dayOfMonth, at.hour, at.minute, at.second, ext)

    /** Adds " 2", " 3"… before the extension until the name is free, so nothing is overwritten. */
    fun unique(name: String, taken: Set<String>): String {
        if (name !in taken) return name
        val dot = name.lastIndexOf('.')
        val stem = if (dot < 0) name else name.substring(0, dot)
        val ext = if (dot < 0) "" else name.substring(dot)
        var n = 2
        while ("$stem $n$ext" in taken) n++
        return "$stem $n$ext"
    }
}
