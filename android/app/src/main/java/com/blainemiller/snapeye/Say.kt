package com.blainemiller.snapeye

import android.app.Application
import androidx.annotation.StringRes

/**
 * The app's words for code that has no Compose or Context at hand (errors from the remote client, notices
 * from a service). Installed once by [SnapEyeApplication]; it reads the same string resources,
 * so every message follows the phone's language.
 */
object Say {
    @Volatile private var app: Application? = null

    fun install(application: Application) { app = application }

    fun t(@StringRes id: Int, vararg args: Any): String {
        val c = checkNotNull(app) { "Say.install was not called" }
        return c.getString(id, *args)
    }
}
