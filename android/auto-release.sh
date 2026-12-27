#!/bin/sh
# Releases that make themselves, on the machine that holds the signing key (timers run this).
#
#   auto-release.sh tags     a tag android-v* that isn't published yet: built, signed, checked
#                            and put in the F-Droid repo. The GitHub mirror then attaches that
#                            APK to the tag's release (.github/workflows/android-release.yml),
#                            and git.softnoise.space shows it from there
#   auto-release.sh update   the crates the app is built from, brought up to date (cargo update,
#                            inside what the Cargo.toml files allow). When any changed, the tests
#                            pass, it builds and it starts in an emulator (smoke-test.sh): the
#                            next version, committed, tagged, published
#
#   auto-release.sh youtube  the ways the app asks YouTube for songs, tried (youtube-check.py).
#                            When the first stops working and there's a better list, it's put in
#                            the branch "youtube", where the apps fetch it: no new version needed
#
# "update" only works from a released commit: commits made since the last tag wait for a tag of
# their own, so nothing unfinished goes out by itself. A step that fails stops it there, with
# nothing pushed; the next run starts again from what's on the server.
#
# Everything is built in the container (Containerfile) with podman. Settings come from the
# environment, or from ~/.config/nekozame-tunes/release.env:
#   NZT_WORK        a folder for the checkout (src/), the Android SDK (sdk/), the F-Droid repo
#                   (fdroid/) and what cargo and Gradle keep
#   NZT_KEYS        the folder with nekozame-tunes.jks and nekozame-tunes.pass (the release key),
#                   and fdroid-repo.p12 and fdroid-repo.pass (the F-Droid repo's own key)
#   NZT_CERT        the release key's SHA-256: a build signed with anything else isn't published
#   NZT_GIT         the source, fetched from and pushed to
#   NZT_FDROID_GIT  where the F-Droid repo is pushed (served as NZT_FDROID_URL)
#   NZT_BACKUP_GIT  another place the source is pushed to (optional)
#   NZT_IMAGE       the container's image (nekozame-android-build by default)
set -eu
[ -f "$HOME/.config/nekozame-tunes/release.env" ] && . "$HOME/.config/nekozame-tunes/release.env"
: "${NZT_WORK:?}" "${NZT_KEYS:?}" "${NZT_CERT:?}" "${NZT_GIT:?}" "${NZT_FDROID_GIT:?}" "${NZT_FDROID_URL:?}"
IMAGE=${NZT_IMAGE:-localhost/nekozame-android-build}
PKG=org.nekozame.tunes
BRANCH=android
SRC=$NZT_WORK/src
FD=$NZT_WORK/fdroid
DONE=$NZT_WORK/published

say() { echo "$(date '+%Y-%m-%d %H:%M') $*"; }
die() { say "$*"; exit 1; }

# one at a time
exec 9>"$NZT_WORK/lock"
flock -n 9 || exit 0

# box COMMAND: in the container, in the source
box() {
    mkdir -p "$NZT_WORK/cargo" "$NZT_WORK/target" "$NZT_WORK/cache" "$NZT_WORK/gradle" "$FD"
    nice -n 19 podman run --rm \
        -v "$SRC":/src -v "$NZT_WORK/sdk":/sdk:ro -v "$NZT_KEYS":/keys:ro -v "$FD":/fdroid \
        -v "$NZT_WORK/cargo":/usr/local/cargo/registry -v "$NZT_WORK/target":/target \
        -v "$NZT_WORK/cache":/cache -v "$NZT_WORK/gradle":/gradle \
        -e ANDROID_HOME=/sdk -e CARGO_TARGET_DIR=/target -e NZT_CACHE=/cache -e GRADLE_USER_HOME=/gradle \
        -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}" -e GRADLE_WORKERS=4 -e CARGO_TERM_COLOR=never \
        -w /src "$IMAGE" sh -c "git config --global --add safe.directory /src; $1"
}

# the source as the server has it, nothing of an earlier run left over
fresh() {
    [ -d "$SRC/.git" ] || git clone -q -b "$BRANCH" "$NZT_GIT" "$SRC"
    git -C "$SRC" remote set-url origin "$NZT_GIT"
    git -C "$SRC" fetch -q --prune --tags origin
    git -C "$SRC" checkout -q -f -B "$BRANCH" "origin/$BRANCH"
    git -C "$SRC" reset -q --hard "origin/$BRANCH"
}

code() { sed -n 's/.*versionCode = \([0-9]*\).*/\1/p' "$SRC/android/app/build.gradle.kts"; }
name() { sed -n 's/.*versionName = "\(.*\)".*/\1/p' "$SRC/android/app/build.gradle.kts"; }

# the signed APK of what's checked out
build() {
    box "RELEASE=1 ABI=arm64-v8a NZT_KEYSTORE=/keys/nekozame-tunes.jks NZT_KEYSTORE_PASS=/keys/nekozame-tunes.pass ./android/build.sh" >"$NZT_WORK/build.log" 2>&1 \
        || { tail -n 30 "$NZT_WORK/build.log"; die "the build failed (all of it in $NZT_WORK/build.log)"; }
    cert=$(box "/sdk/build-tools/36.1.0/apksigner verify --print-certs android/app/build/outputs/apk/release/app-release.apk" \
        | sed -n 's/^Signer #1 certificate SHA-256 digest: //p')
    [ "$cert" = "$NZT_CERT" ] || die "the APK isn't signed with the release key: not published"
}

# an update isn't published before it has been seen to start: the x86-64 build, in an emulator
# without a window or sound (smoke-test.sh)
smoke() {
    if [ ! -e /dev/kvm ] || [ ! -d "$NZT_WORK/sdk/emulator" ]; then
        die "no emulator on this machine (KVM, and the SDK's emulator): an update isn't released unseen"
    fi
    box "RELEASE=1 ABI=x86_64 NZT_KEYSTORE=/keys/nekozame-tunes.jks NZT_KEYSTORE_PASS=/keys/nekozame-tunes.pass ./android/build.sh" >"$NZT_WORK/build.log" 2>&1 \
        || { tail -n 30 "$NZT_WORK/build.log"; die "the build for the emulator failed (all of it in $NZT_WORK/build.log)"; }
    mkdir -p "$NZT_WORK/avd"
    nice -n 19 podman run --rm --device /dev/kvm --group-add keep-groups \
        -v "$SRC":/src:ro -v "$NZT_WORK/sdk":/sdk:ro -v "$NZT_WORK/avd":/avd \
        -e ANDROID_HOME=/sdk -e ANDROID_SDK_ROOT=/sdk -e ANDROID_AVD_HOME=/avd \
        "$IMAGE" sh /src/android/smoke-test.sh /src/android/app/build/outputs/apk/release/app-release.apk >"$NZT_WORK/smoke.log" 2>&1 \
        || { tail -n 20 "$NZT_WORK/smoke.log"; die "it doesn't start in the emulator: nothing released"; }
    say "it starts in the emulator"
}

# publish TAG: built from the tag, into the F-Droid repo, pushed
publish() {
    git -C "$SRC" checkout -q -f --detach "$1"
    c=$(code)
    n=$(name)
    [ "android-v$n" = "$1" ] || die "$1 says version $n in build.gradle.kts: not published"
    say "$1: building"
    build
    # (the F-Droid repo's own files as they are now, not as the tag had them: its address and
    # its page aren't a version's)
    git -C "$SRC" checkout -q "origin/$BRANCH" -- android/fdroid
    mkdir -p "$FD/repo" "$FD/metadata"
    cp "$SRC/android/app/build/outputs/apk/release/app-release.apk" "$FD/repo/${PKG}_$c.apk"
    # its page in F-Droid: the store texts and pictures (fastlane's names, as F-Droid's own)
    rm -rf "$FD/metadata/$PKG"
    cp "$SRC/android/fdroid/$PKG.yml" "$FD/metadata/$PKG.yml"
    # (the version F-Droid suggests is the one published now, whatever the file was left
    # saying: with an older one there, clients take the new ones for betas and don't offer them)
    sed -i "s/^CurrentVersion: .*/CurrentVersion: $n/; s/^CurrentVersionCode: .*/CurrentVersionCode: $c/" "$FD/metadata/$PKG.yml"
    for l in "$SRC"/android/fastlane/metadata/android/*/; do
        to=$FD/metadata/$PKG/$(basename "$l")
        mkdir -p "$to"
        cp "$l/title.txt" "$to/name.txt"
        cp "$l/short_description.txt" "$to/summary.txt"
        cp "$l/full_description.txt" "$to/description.txt"
        [ -d "$l/changelogs" ] && cp -r "$l/changelogs" "$to/"
        [ -d "$l/images" ] && cp -r "$l/images/." "$to/"
    done
    cp "$SRC/android/fdroid/config.yml" "$FD/config.yml"
    chmod 600 "$FD/config.yml"
    cp "$SRC/android/fastlane/metadata/android/en-US/images/icon.png" "$FD/repo-icon.png"
    # (the repo's own icon when the machine has one, repo-icon.png by the work folder: whose
    # repo it is, not the app's picture)
    [ -f "$NZT_WORK/repo-icon.png" ] && cp "$NZT_WORK/repo-icon.png" "$FD/repo-icon.png"
    mkdir -p "$FD/repo/icons"
    cp "$FD/repo-icon.png" "$FD/repo/icons/repo-icon.png"
    # (Droid-ify shows a repo's icon from icons/icon.png only, whatever the index names)
    cp "$FD/repo-icon.png" "$FD/repo/icons/icon.png"
    # the three newest versions stay
    ls "$FD/repo" | sed -n "s/^${PKG}_\\([0-9]*\\)\\.apk$/\\1/p" | sort -n | head -n -3 | while read -r old; do
        rm -f "$FD/repo/${PKG}_$old.apk"
    done
    box "cd /fdroid && FDROID_PASS=\$(cat /keys/fdroid-repo.pass) fdroid update --pretty" >"$NZT_WORK/fdroid.log" 2>&1 \
        || { tail -n 30 "$NZT_WORK/fdroid.log"; die "the F-Droid repo couldn't be made"; }
    [ -f "$FD/repo/${PKG}_$c.apk" ] && [ -f "$FD/repo/entry.jar" ] || die "the F-Droid repo is missing the APK or its index"
    # pushed as one commit over the last: the APKs are big, and their history is the tags'
    t=$(mktemp -d)
    cp -r "$FD/repo" "$t/repo"
    sed -e "s|@URL@|$NZT_FDROID_URL|g" -e "s|@VERSION@|$n|g" "$SRC/android/fdroid/index.html" >"$t/index.html"
    cp "$SRC/android/fdroid/repo-README.md" "$t/README.md"
    : >"$t/.nojekyll"
    git -C "$t" init -q -b main
    git -C "$t" -c user.name="$(git -C "$SRC" config user.name)" -c user.email="$(git -C "$SRC" config user.email)" \
        add -A
    git -C "$t" -c user.name="$(git -C "$SRC" config user.name)" -c user.email="$(git -C "$SRC" config user.email)" \
        commit -q -m "nekozame Tunes $n"
    git -C "$t" push -q -f "$NZT_FDROID_GIT" main || { rm -rf "$t"; die "the F-Droid repo couldn't be pushed"; }
    rm -rf "$t"
    echo "$1" >>"$DONE"
    say "$1: published"
}

tags() {
    fresh
    touch "$DONE"
    for t in $(git -C "$SRC" tag -l 'android-v*' --sort=v:refname); do
        grep -qx "$t" "$DONE" || publish "$t"
    done
}

update() {
    fresh
    last=$(git -C "$SRC" describe --tags --match 'android-v*' --abbrev=0 2>/dev/null) || die "no release yet: the first one is tagged by hand"
    if [ "$(git -C "$SRC" rev-parse HEAD)" != "$(git -C "$SRC" rev-parse "$last^{commit}")" ]; then
        say "commits since $last wait for a tag of their own: nothing updated"
        return 0
    fi
    box "cargo update -q" || die "cargo update failed"
    if git -C "$SRC" diff --quiet -- Cargo.lock; then
        say "nothing new"
        return 0
    fi
    # which, for the commit: "name 1.2.3 → 1.2.4"
    what=$(git -C "$SRC" diff -U2 -- Cargo.lock | awk '
        /^[ +-]name = / { n = $3; gsub(/"/, "", n); o = "" }
        /^-version = / { o = $3; gsub(/"/, "", o) }
        /^\+version = / { v = $3; gsub(/"/, "", v); if (o != "") print n " " o " → " v; o = "" }' | sort -u)
    say "updated: $(echo "$what" | tr '\n' ',' | sed 's/,$//; s/,/, /g')"
    box "cargo test -q -p nekozame-tunes-core --locked" >"$NZT_WORK/test.log" 2>&1 \
        || { tail -n 30 "$NZT_WORK/test.log"; git -C "$SRC" reset -q --hard; die "the tests fail with the new crates: nothing released"; }
    # the next version: 1.0.3 → 1.0.4, and Android's own number one up
    c=$(($(code) + 1))
    n=$(name)
    n=${n%.*}.$((${n##*.} + 1))
    sed -i "s/versionCode = [0-9]*/versionCode = $c/; s/versionName = \".*\"/versionName = \"$n\"/" "$SRC/android/app/build.gradle.kts"
    sed -i "/^\[workspace.package\]/,/^\[/ s/^version = \".*\"/version = \"$n\"/" "$SRC/Cargo.toml"
    box "cargo update -q --workspace" || die "the version couldn't be written to Cargo.lock"
    f=$SRC/android/fastlane/metadata/android
    echo "The libraries it's built from, brought up to date." >"$f/en-US/changelogs/$c.txt"
    # (the other languages' notes, when the store texts have them)
    [ ! -d "$f/es-ES/changelogs" ] || echo "Las bibliotecas con las que está hecha, puestas al día." >"$f/es-ES/changelogs/$c.txt"
    [ ! -d "$f/ca/changelogs" ] || echo "Les biblioteques amb què està feta, posades al dia." >"$f/ca/changelogs/$c.txt"
    say "android-v$n: trying it"
    smoke
    build
    git -C "$SRC" add -A
    git -C "$SRC" commit -q -m "$n: crates brought up to date" -m "$what"
    # (a tag with a note of its own: GitHub and git.softnoise.space give it a release page, with its APK)
    git -C "$SRC" tag -a "android-v$n" -m "nekozame Tunes $n"
    git -C "$SRC" push -q origin "$BRANCH" "android-v$n" || die "couldn't push $n"
    [ -z "${NZT_BACKUP_GIT:-}" ] || git -C "$SRC" push -q "$NZT_BACKUP_GIT" "$BRANCH" "android-v$n" || say "the backup wasn't pushed"
    publish "android-v$n"
}

youtube() {
    fresh
    t=$(mktemp -d)
    # the list the apps have now: the branch's, or the source's while there's none
    git -C "$SRC" show origin/youtube:youtube.json >"$t/now.json" 2>/dev/null || cp "$SRC/youtube.json" "$t/now.json"
    r=0
    python3 "$SRC/android/youtube-check.py" "$t/now.json" "$t/youtube.json" >"$NZT_WORK/youtube.log" 2>&1 || r=$?
    case $r in
        0) say "YouTube: fine" ;;
        10)
            git -C "$t" init -q -b youtube
            git -C "$t" add youtube.json
            git -C "$t" -c user.name="$(git -C "$SRC" config user.name)" -c user.email="$(git -C "$SRC" config user.email)" \
                commit -q -m "The ways YouTube is asked, brought up to date"
            git -C "$t" push -q -f "$NZT_GIT" youtube || { rm -rf "$t"; die "YouTube: the new list couldn't be pushed"; }
            say "YouTube: $(tail -n 1 "$NZT_WORK/youtube.log")"
            ;;
        *) rm -rf "$t"; tail -n 12 "$NZT_WORK/youtube.log"; die "YouTube: nothing works, it needs a fix by hand" ;;
    esac
    rm -rf "$t"
}

case "${1:-}" in
    tags) tags ;;
    update) update ;;
    youtube) youtube ;;
    *) echo "auto-release.sh tags | update | youtube"; exit 1 ;;
esac
