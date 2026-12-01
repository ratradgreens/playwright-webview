#!/bin/bash
# Builds examples/android-minimal into an APK without Gradle: cargo-ndk, aapt2, javac, d8, apksigner.
# Needs ANDROID_HOME (default ~/Android/Sdk) with build-tools 35, platform 35 and NDK 27, a JDK 17+, and
# cargo-ndk (SKIP_CARGO=1 uses a library built earlier). ABI defaults to x86_64 (emulators, Waydroid); set ABI=arm64-v8a for phones.
set -euo pipefail
cd "$(dirname "$0")"
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
BT=$SDK/build-tools/35.0.0
JAR=$SDK/platforms/android-35/android.jar
ABI=${ABI:-x86_64}
OUT=${OUT:-../../target/android-minimal}
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* | sort -V | tail -1)}
rm -rf "$OUT" && mkdir -p "$OUT/classes" "$OUT/apk/lib/$ABI"
[ -n "${SKIP_CARGO:-}" ] || cargo ndk -t "$ABI" --platform 24 build --release -p android-minimal
cp ../../target/"$(case $ABI in x86_64) echo x86_64-linux-android;; arm64-v8a) echo aarch64-linux-android;; *) echo "unsupported ABI $ABI" >&2; exit 1;; esac)"/release/libpwwv_example.so "$OUT/apk/lib/$ABI/"
"$BT/aapt2" link -I "$JAR" --manifest AndroidManifest.xml -o "$OUT/base.apk"
javac -source 11 -target 11 -Xlint:-options -cp "$JAR" -d "$OUT/classes" $(find java ../../crates/playwright-webview/android/java -name '*.java')
"$BT/d8" --lib "$JAR" --min-api 24 --output "$OUT/apk" $(find "$OUT/classes" -name '*.class')
(cd "$OUT/apk" && zip -qr ../base.apk classes.dex lib)
"$BT/zipalign" -f -p 4 "$OUT/base.apk" "$OUT/aligned.apk"
KS=${KEYSTORE:-$HOME/.android/pwwv-debug.keystore}
[ -f "$KS" ] || keytool -genkeypair -keystore "$KS" -storepass android -keypass android -alias pwwv -keyalg RSA -validity 10000 -dname CN=pwwv-debug >/dev/null
"$BT/apksigner" sign --ks "$KS" --ks-pass pass:android --out "$OUT/android-minimal.apk" "$OUT/aligned.apk"
ls -l "$OUT/android-minimal.apk"
