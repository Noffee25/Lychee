#!/usr/bin/env bash
# Build the Android app:
#
#   packaging/android/build-apk.sh [VERSION] [OUTDIR]
#
# Makes OUTDIR/Lychee-VERSION-android.apk (VERSION defaults to the workspace version, OUTDIR to
# target/android). No Gradle: Rust builds liblychee.so for each ABI with the NDK's clang, and the
# SDK's own tools do the rest (aapt2 for the manifest and resources, javac and d8 for the Java side
# in java/, zipalign and apksigner).
#
# Needs:
#   ANDROID_HOME        the Android SDK, with a platform (android-35 or later), build-tools and an NDK
#                       (r27 or later; ANDROID_NDK_HOME picks one)
#   JAVA_HOME           a JDK 17 (or javac on the PATH)
#   rustup targets      aarch64-linux-android (and the others in ABIS)
#
# Optional:
#   ABIS                ABIs to include, default "arm64-v8a" (also: armeabi-v7a, x86_64, x86)
#   ANDROID_KEYSTORE    the release keystore; with ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS and
#                       ANDROID_KEY_PASSWORD (defaults to the keystore password). Without it, the APK
#                       is signed with a throwaway debug key, which can't update a release install.
#   ANDROID_PLATFORM, ANDROID_BUILD_TOOLS_VERSION
#                       the platform (android-35) and build-tools (35.0.0) to use instead of the newest
#                       installed. Slint's build script reads the same two for its Java helper.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/packaging/android"
version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n1)}"
out="${2:-$root/target/android}"
abis="${ABIS:-arm64-v8a}"
min_sdk=26
target_sdk=35

: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
export ANDROID_HOME
if [ -z "${JAVA_HOME:-}" ]; then
    JAVA_HOME="$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")"
fi
export JAVA_HOME

newest() { ls -1 "$1" 2>/dev/null | sort -V | tail -n1; }
build_tools="$ANDROID_HOME/build-tools/${ANDROID_BUILD_TOOLS_VERSION:-$(newest "$ANDROID_HOME/build-tools")}"
if [ -n "${ANDROID_PLATFORM:-}" ]; then
    platform="$ANDROID_HOME/platforms/android-${ANDROID_PLATFORM#android-}"
else
    platform="$(ls -1d "$ANDROID_HOME"/platforms/android-* 2>/dev/null | sort -V | tail -n1)"
fi
android_jar="$platform/android.jar"
ndk="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/$(newest "$ANDROID_HOME/ndk")}"
toolchain="$(ls -1d "$ndk"/toolchains/llvm/prebuilt/* | head -n1)/bin"
# android.jar has no java.lang.invoke.LambdaMetafactory, which javac needs for lambdas; the
# build-tools' stubs provide it (as the Android Gradle plugin does).
lambda_stubs="$build_tools/core-lambda-stubs.jar"
for tool in "$build_tools/aapt2" "$build_tools/d8" "$build_tools/zipalign" "$build_tools/apksigner" \
    "$android_jar" "$lambda_stubs" "$toolchain/clang" "$JAVA_HOME/bin/javac"; do
    [ -e "$tool" ] || { echo "missing: $tool" >&2; exit 1; }
done

# 1.2.3 -> 10203: every release gets a higher version code.
IFS=. read -r major minor patch <<<"${version%%[-+]*}"
version_code=$((major * 10000 + minor * 100 + patch))

mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/apk" "$work/classes" "$work/gen"

echo "Lychee $version (version code $version_code) for $abis"

# --- The Rust app, one shared library per ABI ---------------------------------------------------
for abi in $abis; do
    case "$abi" in
        arm64-v8a) triple=aarch64-linux-android clang=aarch64-linux-android ;;
        armeabi-v7a) triple=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
        x86_64) triple=x86_64-linux-android clang=x86_64-linux-android ;;
        x86) triple=i686-linux-android clang=i686-linux-android ;;
        *) echo "unknown ABI $abi" >&2; exit 1 ;;
    esac
    var="$(echo "$triple" | tr 'a-z-' 'A-Z_')"
    cc_var="$(echo "$triple" | tr '-' '_')"
    export "CC_$cc_var=$toolchain/$clang$min_sdk-clang"
    export "CXX_$cc_var=$toolchain/$clang$min_sdk-clang++"
    export "AR_$cc_var=$toolchain/llvm-ar"
    export "CARGO_TARGET_${var}_LINKER=$toolchain/$clang$min_sdk-clang"
    # 16 KB pages (Android 15 devices can use them).
    export "CARGO_TARGET_${var}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
    (cd "$root" && cargo rustc -p lychee --lib --release --locked --target "$triple" --crate-type cdylib)
    mkdir -p "$work/apk/lib/$abi"
    cp "$root/target/$triple/release/liblychee.so" "$work/apk/lib/$abi/"
done

# --- Manifest, resources and the Java side ------------------------------------------------------
"$build_tools/aapt2" compile --dir "$here/res" -o "$work/res.zip"
"$build_tools/aapt2" link -o "$work/base.apk" -I "$android_jar" \
    --manifest "$here/AndroidManifest.xml" \
    --min-sdk-version "$min_sdk" --target-sdk-version "$target_sdk" \
    --version-code "$version_code" --version-name "$version" \
    --java "$work/gen" "$work/res.zip"
"$JAVA_HOME/bin/javac" -source 8 -target 8 -bootclasspath "$android_jar:$lambda_stubs" -encoding UTF-8 -Xlint:-options \
    -d "$work/classes" "$work/gen/io/github/noffee25/lychee/R.java" "$here"/java/io/github/noffee25/lychee/*.java
"$build_tools/d8" --release --min-api "$min_sdk" --lib "$android_jar" --output "$work/apk" \
    $(find "$work/classes" -name '*.class')

# --- Put it together, align and sign -----------------------------------------------------------
cp "$work/base.apk" "$work/unaligned.apk"
(cd "$work/apk" && zip -q -r "$work/unaligned.apk" classes.dex lib)
"$build_tools/zipalign" -P 16 -f 4 "$work/unaligned.apk" "$work/aligned.apk"

apk="$out/Lychee-$version-android.apk"
if [ -n "${ANDROID_KEYSTORE:-}" ]; then
    : "${ANDROID_KEYSTORE_PASSWORD:?set ANDROID_KEYSTORE_PASSWORD}"
    : "${ANDROID_KEY_ALIAS:?set ANDROID_KEY_ALIAS}"
    export ANDROID_KEY_PASSWORD="${ANDROID_KEY_PASSWORD:-$ANDROID_KEYSTORE_PASSWORD}"
    "$build_tools/apksigner" sign --ks "$ANDROID_KEYSTORE" --ks-key-alias "$ANDROID_KEY_ALIAS" \
        --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
        --out "$apk" "$work/aligned.apk"
else
    debug_ks="$out/debug.keystore"
    if [ ! -f "$debug_ks" ]; then
        "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$debug_ks" -storepass android -keypass android \
            -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
            -dname "CN=Lychee Debug" >/dev/null 2>&1
    fi
    echo "warning: no ANDROID_KEYSTORE, signing with a debug key ($debug_ks)" >&2
    "$build_tools/apksigner" sign --ks "$debug_ks" --ks-pass pass:android --key-pass pass:android \
        --out "$apk" "$work/aligned.apk"
fi
"$build_tools/apksigner" verify "$apk"
rm -f "$apk.idsig"
echo "built $apk ($(du -h "$apk" | cut -f1))"
