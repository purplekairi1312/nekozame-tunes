#!/bin/sh
# smoke-test.sh APK: the app started in an emulator, without a window or sound (auto-release.sh
# runs this in the container before an update publishes itself). It passes when the app is
# still running after 40 seconds with nothing fatal in the log. Needs /dev/kvm, and the SDK's
# emulator and the system image named here.
set -eu
APK=$1
IMAGE="system-images;android-36;aosp_atd;x86_64"
PATH=$PATH:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$ANDROID_HOME/cmdline-tools/latest/bin
# a new device each time: one left by a run cut short keeps its locks, and never starts again
export ANDROID_AVD_HOME="${ANDROID_AVD_HOME:-$HOME/.android/avd}/once"
rm -rf "$ANDROID_AVD_HOME"
mkdir -p "$ANDROID_AVD_HOME"
echo no | avdmanager create avd -n smoke -k "$IMAGE" -d pixel_6 >/dev/null 2>&1
emulator -avd smoke -no-window -no-audio -no-boot-anim -no-snapshot -wipe-data -gpu swiftshader_indirect -memory 2048 >/tmp/emulator.log 2>&1 &
timeout 120 adb wait-for-device || { tail -n 20 /tmp/emulator.log; echo "the emulator didn't start"; exit 2; }
i=0
until [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do
    i=$((i + 1))
    [ $i -lt 120 ] || { echo "the emulator didn't finish starting"; adb emu kill || true; exit 2; }
    sleep 5
done
adb install -r "$APK" >/dev/null
adb logcat -c
adb shell monkey -p org.nekozame.tunes -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1
sleep 40
pid=$(adb shell pidof org.nekozame.tunes | tr -d '\r' || true)
fatal=$(adb logcat -d | grep -E "FATAL EXCEPTION|Fatal signal|panicked at" | head -n 5 || true)
adb emu kill >/dev/null 2>&1 || true
[ -n "$fatal" ] && echo "$fatal"
[ -n "$pid" ] || echo "the app stopped by itself"
[ -n "$pid" ] && [ -z "$fatal" ]
