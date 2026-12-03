// Google's public mirror of Maven Central comes first: shared CI runners get HTTP 429 from Maven Central
// itself. Artifacts the mirror does not have (404) fall through to the real repositories.
val centralMirror = "https://maven-central.storage-download.googleapis.com/maven2/"

pluginManagement {
    repositories {
        google()
        maven(url = "https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven(url = centralMirror)
        mavenCentral()
    }
}
rootProject.name = "SnapEye"
include(":app")
