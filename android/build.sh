#!/bin/sh
# Builds the APK: the Rust library, then Gradle packs it with the Java shim.
# Needs: Rust with the Android target, a JDK, ANDROID_HOME with the SDK and NDK
# (versions in app/build.gradle.kts). ABI=x86_64 for the emulator; arm64-v8a by default.
# Gradle itself is fetched once, a pinned version checked against its sha256.
# RELEASE=1: the release APK, everything built from source (Skia too, with the system's gn
# and ninja: Debian's generate-ninja and ninja-build), the same bytes from the same source
# (build paths mapped away, the commit's time for every timestamp); signed when NZT_KEYSTORE
# and NZT_KEYSTORE_PASS are set (see app/build.gradle.kts), unsigned otherwise.
set -eu
cd "$(dirname "$0")"
ABI=${ABI:-arm64-v8a}
GRADLE_VERSION=9.9.1
GRADLE_SHA256=d8a18a7a841dd5df825d35a685fad6f2d7f12ac0c280e57b67c27b4a520ba228

export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/30.0.16248370}"
case "$ABI" in
    arm64-v8a) TRIPLE=aarch64-linux-android ;;
    x86_64) TRIPLE=x86_64-linux-android ;;
    *) echo "ABI: arm64-v8a or x86_64"; exit 1 ;;
esac
API=26
TC="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64"
T=$(echo "$TRIPLE" | tr - _)
TU=$(echo "$T" | tr a-z A-Z)
export ANDROID_NDK="$ANDROID_NDK_HOME" ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
export "CC_$T=$TC/bin/$TRIPLE$API-clang" "CXX_$T=$TC/bin/$TRIPLE$API-clang++" "AR_$T=$TC/bin/llvm-ar"
export "CARGO_TARGET_${TU}_LINKER=$TC/bin/$TRIPLE$API-clang"
# bindgen (RustyPipe's JavaScript engine) reads the NDK's C headers with the NDK's libclang
export LIBCLANG_PATH="${LIBCLANG_PATH:-$TC/lib}"
# (clang's own headers by its resource dir, so C++'s come first where they should: Skia's
# bindings, made when Skia is built from source, are C++)
export "BINDGEN_EXTRA_CLANG_ARGS_$T=--sysroot=$TC/sysroot -resource-dir=$(ls -d "$TC"/lib/clang/* | head -n1) -D__ANDROID_MIN_SDK_VERSION__=$API"
# Slint compiles a Java helper of its own against this
export ANDROID_JAR="${ANDROID_JAR:-$ANDROID_HOME/platforms/android-36/android.jar}"

# MilkDrop: projectM, built from its own source for this ABI (once), with the SDK's CMake
PM_VERSION=4.1.3
PM_SHA256=fedb7064306da219ab0dfac2f1080f1cf594b720fa039dfad29b2c55381db614
PM_OUT="${CARGO_TARGET_DIR:-$(pwd)/../target}/projectm/$ABI"
if [ ! -f "$PM_OUT/lib/libprojectM-4.a" ]; then
    cache="${NZT_CACHE:-$HOME/.cache/nekozame-tunes-android}"
    tarball="$cache/libprojectM-$PM_VERSION.tar"
    mkdir -p "$cache"
    [ -f "$tarball" ] || curl -fsSL -o "$tarball" "https://github.com/projectM-visualizer/projectm/releases/download/v$PM_VERSION/libprojectM-$PM_VERSION.tar.gz"
    echo "$PM_SHA256  $tarball" | sha256sum -c - >/dev/null
    rm -rf "$PM_OUT"
    mkdir -p "$PM_OUT/src"
    tar xf "$tarball" -C "$PM_OUT/src"
    CM="$ANDROID_HOME/cmake/4.1.2/bin"
    "$CM/cmake" -S "$PM_OUT/src/libprojectM-$PM_VERSION" -B "$PM_OUT/build" -G Ninja -DCMAKE_MAKE_PROGRAM="$CM/ninja" \
        -DCMAKE_TOOLCHAIN_FILE="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" -DANDROID_ABI="$ABI" -DANDROID_PLATFORM=$API \
        -DANDROID_STL=c++_shared -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DENABLE_PLAYLIST=ON -DBUILD_TESTING=OFF \
        -DCMAKE_C_FLAGS="-ffile-prefix-map=$PM_OUT=/projectm" -DCMAKE_CXX_FLAGS="-ffile-prefix-map=$PM_OUT=/projectm" \
        -DCMAKE_INSTALL_PREFIX="$PM_OUT" >/dev/null
    "$CM/cmake" --build "$PM_OUT/build" --parallel "${CARGO_BUILD_JOBS:-12}" >/dev/null
    "$CM/cmake" --install "$PM_OUT/build" >/dev/null
fi
export PROJECTM_DIR="$PM_OUT"

if [ "${RELEASE:-}" = 1 ]; then
    # Slint's renderer, Skia: built here from its own source (its pinned version), not
    # fetched as a ready-made library
    export FORCE_SKIA_BUILD=1
    export SKIA_GN_COMMAND="${SKIA_GN_COMMAND:-$(command -v gn)}" SKIA_NINJA_COMMAND="${SKIA_NINJA_COMMAND:-$(command -v ninja)}"
    top=$(cd .. && pwd)
    export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$top" log -1 --format=%ct 2>/dev/null || echo 1)}"
    # (the target folder too, last so it wins inside the source: files generated there, like
    # Slint's screens, are compiled in)
    target="${CARGO_TARGET_DIR:-$top/target}"
    export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$top=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$target=/target"
    export "CFLAGS_$T=-ffile-prefix-map=$top=/src -ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/cargo"
    export "CXXFLAGS_$T=-ffile-prefix-map=$top=/src -ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/cargo"
    GRADLE_TASK=${GRADLE_TASK:-assembleRelease}
fi

cargo build --profile android --target "$TRIPLE" -p nekozame-tunes-android
# Skia (Slint's renderer) is C++: the NDK's libc++ goes in the APK with the app
rm -rf app/src/main/jniLibs
mkdir -p "app/src/main/jniLibs/$ABI"
cp "${CARGO_TARGET_DIR:-../target}/$TRIPLE/android/libnekozame_tunes.so" "$TC/sysroot/usr/lib/$TRIPLE/libc++_shared.so" "app/src/main/jniLibs/$ABI/"

if command -v gradle >/dev/null 2>&1; then
    GRADLE=gradle
else
    G="${GRADLE_USER_HOME:-$HOME/.gradle}/nekozame/gradle-$GRADLE_VERSION"
    if [ ! -x "$G/bin/gradle" ]; then
        mkdir -p "$(dirname "$G")"
        zip="$(dirname "$G")/gradle-$GRADLE_VERSION-bin.zip"
        curl -fsSL -o "$zip" "https://services.gradle.org/distributions/gradle-$GRADLE_VERSION-bin.zip"
        echo "$GRADLE_SHA256  $zip" | sha256sum -c -
        (cd "$(dirname "$G")" && unzip -q "$zip" && rm "$zip")
    fi
    GRADLE="$G/bin/gradle"
fi
"$GRADLE" --no-daemon -q --max-workers="${GRADLE_WORKERS:-4}" "${GRADLE_TASK:-assembleDebug}"
ls app/build/outputs/apk/*/*.apk
