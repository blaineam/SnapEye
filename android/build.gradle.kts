// SnapEye for Android (Kotlin, Jetpack Compose). Plugin versions match Blip's Android build.
plugins {
    id("com.android.application") version "8.13.2" apply false
    id("org.jetbrains.kotlin.android") version "2.0.21" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.0.21" apply false
}

// SNAPEYE_ANDROID_BUILD_DIR moves build output out of the source tree (iCloud-synced checkouts).
System.getenv("SNAPEYE_ANDROID_BUILD_DIR")?.takeIf { it.isNotBlank() }?.let { base ->
    allprojects {
        layout.buildDirectory.set(File(base, if (this == rootProject) "root" else name))
    }
}
