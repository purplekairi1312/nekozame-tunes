// the Android app's packaging; the app itself is the Rust crate here (build.sh builds both)
pluginManagement {
    repositories {
        google()
        mavenCentral()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "nekozame-tunes"
include(":app")
