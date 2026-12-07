package com.blainemiller.snapeye

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.blainemiller.snapeye.remote.KeystorePairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.ui.SnapEyeApp

class MainActivity : ComponentActivity() {
    // The remote keeps its pairing in the model; the model outlives rotation through the activity's last instance.
    private val remote by lazy { RemoteModel(KeystorePairingStore(applicationContext)) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { SnapEyeApp(remote) }
    }
}
