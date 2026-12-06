package com.blainemiller.snapeye

import android.app.Application

class SnapEyeApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        Say.install(this)
    }
}
