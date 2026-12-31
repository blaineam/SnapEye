package com.blainemiller.snapeye

import android.app.Application
import android.content.Context
import androidx.test.runner.AndroidJUnitRunner
import com.blainemiller.snapeye.ui.ViewerLook

/**
 * The welcome dialog covers the screen on a first run; every test but its own starts as an app that has been welcomed.
 * The recording viewer waits for Play, but in the test of that.
 */
class SnapEyeTestRunner : AndroidJUnitRunner() {
    override fun callApplicationOnCreate(app: Application?) {
        app?.getSharedPreferences("onboarding", Context.MODE_PRIVATE)?.edit()?.putBoolean("seen", true)?.commit()
        ViewerLook.playsOnOpen = false
        super.callApplicationOnCreate(app)
    }
}
