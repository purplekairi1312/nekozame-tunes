plugins {
    id("com.android.application")
}

android {
    namespace = "org.nekozame.tunes"
    compileSdk = 36
    buildToolsVersion = "36.1.0"
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "org.nekozame.tunes"
        minSdk = 26
        targetSdk = 36
        versionCode = 18
        versionName = "1.0.0-beta.15.1"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // the release key, when this machine has it (never in the source: NZT_KEYSTORE is its
    // file, NZT_KEYSTORE_PASS a file holding its password); F-Droid signs its own builds
    val keystore = System.getenv("NZT_KEYSTORE")
    val keypass = System.getenv("NZT_KEYSTORE_PASS")?.let { file(it).readText().trim() }
    if (keystore != null && keypass != null) {
        signingConfigs {
            create("release") {
                storeFile = file(keystore)
                storePassword = keypass
                keyAlias = "nekozame-tunes"
                keyPassword = keypass
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // no git details in the APK (they differ between builds of the same source)
            vcsInfo.include = false
            if (keystore != null && keypass != null) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    // F-Droid: no Google-signed blob of dependency info in the APK
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
}
