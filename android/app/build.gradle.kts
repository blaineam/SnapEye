import java.time.Duration

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// Two editions of one app. `-PsnapeyeStore=play` is the Google Play edition: it is free and names no plan, price or
// purchase anywhere, in code or in resources (src/play, src/testPlay). Without it, the APK people download from us
// (src/direct, src/testDirect), whose Remote shows the plan of the computer it is paired with.
val playEdition = when (val store = providers.gradleProperty("snapeyeStore").orNull) {
    null -> false
    "play" -> true
    else -> error("snapeyeStore is '$store'; the only store edition is 'play'")
}
val edition = if (playEdition) "play" else "direct"

android {
    namespace = "com.blainemiller.snapeye"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.blainemiller.snapeye"
        minSdk = 30
        targetSdk = 36
        versionCode = providers.gradleProperty("snapeyeVersionCode").orNull?.toInt() ?: 1000299
        versionName = providers.gradleProperty("snapeyeVersionName").orNull ?: "1.0.2"
        testInstrumentationRunner = "com.blainemiller.snapeye.SnapEyeTestRunner"
        buildConfigField("boolean", "PLAY_EDITION", playEdition.toString())
        ndk { abiFilters += setOf("arm64-v8a", "armeabi-v7a", "x86_64") }
    }

    sourceSets.getByName("main") { java.srcDir("src/$edition/java"); res.srcDir("src/$edition/res") }
    sourceSets.getByName("test").java.srcDir(if (playEdition) "src/testPlay/java" else "src/testDirect/java")

    // Release signing comes from the environment (CI secrets), never from the repository.
    // See design/RELEASING-ANDROID.md. `-PdebugSignedRelease` signs with the debug key for tests.
    val ks = System.getenv("SNAPEYE_ANDROID_KEYSTORE")
    if (!ks.isNullOrEmpty() && File(ks).exists()) {
        signingConfigs.create("release") {
            storeFile = File(ks)
            storePassword = System.getenv("SNAPEYE_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = System.getenv("SNAPEYE_ANDROID_KEY_ALIAS")
            keyPassword = System.getenv("SNAPEYE_ANDROID_KEY_PASSWORD")
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("release")
    } else if (providers.gradleProperty("debugSignedRelease").isPresent) {
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("debug")
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
        allWarningsAsErrors = true
    }
    buildFeatures { compose = true; buildConfig = true }
    packaging { jniLibs.useLegacyPackaging = false }
    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.isReturnDefaultValues = true
    }
    lint {
        warningsAsErrors = true
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "ChromeOsAbiSupport")
        abortOnError = true
        checkReleaseBuilds = false
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("androidx.camera:camera-camera2:1.4.0")
    implementation("androidx.camera:camera-lifecycle:1.4.0")
    implementation("androidx.camera:camera-view:1.4.0")
    implementation("androidx.lifecycle:lifecycle-service:2.8.7")
    implementation("com.google.zxing:core:3.5.3")

    // Phone camera: CameraX would feed Camera2 frames; WebRTC's own Camera2 capturer does the same
    // job with fewer copies, so the picture goes straight to the encoder. libwebrtc is BSD-3-Clause.
    implementation("io.github.webrtc-sdk:android:125.6422.07")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")
    testImplementation("org.json:json:20240303")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation("androidx.test:core-ktx:1.6.1")
    testImplementation("androidx.test.ext:junit:1.2.1")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")
    testImplementation("com.squareup.okhttp3:okhttp-tls:4.12.0")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    androidTestImplementation(composeBom)
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")
    androidTestImplementation("com.squareup.okhttp3:okhttp-tls:4.12.0")
    androidTestImplementation("androidx.test:rules:1.6.1")
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
}

// Robolectric's own downloader got HTTP errors on CI runners. Gradle fetches the Android jar like any
// other dependency, and Robolectric runs offline from that copy.
val robolectricJars by configurations.creating
dependencies {
    robolectricJars("org.robolectric:android-all-instrumented:15-robolectric-12650502-i7")
}
val robolectricDir = layout.buildDirectory.dir("robolectric-jars")
val syncRobolectric = tasks.register<Copy>("syncRobolectricJars") {
    from(robolectricJars); into(robolectricDir)
}
tasks.withType<Test>().configureEach {
    dependsOn(syncRobolectric)
    // A test that waits on the network for ever fails the build instead of holding a runner for hours.
    timeout.set(Duration.ofMinutes(10))
    testLogging { exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL; events("failed") }
    systemProperty("robolectric.offline", "true")
    systemProperty("robolectric.dependency.dir", robolectricDir.get().asFile.absolutePath)
}
