#!/usr/bin/env bash
# Builds the Android app with the plain Android tools: no Gradle, nothing to download.
#
#   android/build.sh                 for every kind of phone
#   android/build.sh x86_64          only for the emulator
#
# Needs Rust with the Android targets, ANDROID_HOME, ANDROID_NDK_HOME and a JDK.
# To sign for real, set VIBELENS_KEYSTORE (a file) and VIBELENS_KEYSTORE_PASSWORD.
set -euo pipefail
cd "$(dirname "$0")/.."

newest() { printf '%s\n' "$@" | sort -V | tail -1; }
tools=$(newest "$ANDROID_HOME"/build-tools/*)
platform=$(newest "$ANDROID_HOME"/platforms/android-*)/android.jar
ndk=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
oldest=26
target=36
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=.- read -r major minor patch _ <<<"$version"
number=$((major * 10000 + minor * 100 + patch))

# A fresh folder each time, so nothing old can slip into the app.
mkdir -p target
out=$(mktemp -d target/android.XXXXXX)
mkdir -p "$out"/{gen,classes,dex}

build() { # abi, Rust target, clang prefix
    local upper=${2//-/_}
    local clang="$ndk/$3$oldest-clang"
    env "CC_$upper=$clang" "AR_$upper=$ndk/llvm-ar" \
        "CARGO_TARGET_${upper^^}_LINKER=$clang" \
        CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
        cargo rustc --locked --release -p vibelens-phone --lib --crate-type cdylib --target "$2"
    mkdir -p "$out/lib/$1"
    cp "target/$2/release/libvibelens_phone.so" "$out/lib/$1/"
}
for abi in "${@:-all}"; do
    case $abi in all | arm64-v8a) build arm64-v8a aarch64-linux-android aarch64-linux-android ;; esac
    case $abi in all | armeabi-v7a) build armeabi-v7a armv7-linux-androideabi armv7a-linux-androideabi ;; esac
    case $abi in all | x86_64) build x86_64 x86_64-linux-android x86_64-linux-android ;; esac
done

"$tools/aapt2" compile --dir android/res -o "$out/res.zip"
"$tools/aapt2" link "$out/res.zip" -I "$platform" --manifest android/AndroidManifest.xml --java "$out/gen" \
    --min-sdk-version $oldest --target-sdk-version $target --version-name "$version" --version-code $number \
    -o "$out/app.apk"
javac --release 17 -Xlint:all,-options,-deprecation -Werror -cp "$platform" -d "$out/classes" \
    android/java/*.java $(find "$out/gen" -name '*.java')
"$tools/d8" --release --min-api $oldest --lib "$platform" --output "$out/dex" $(find "$out/classes" -name '*.class')
(cd "$out" && zip -q -j app.apk dex/classes.dex && zip -q -0 -r app.apk lib)
"$tools/zipalign" -f -P 16 4 "$out/app.apk" "$out/aligned.apk"

if [ -z "${VIBELENS_KEYSTORE:-}" ]; then
    VIBELENS_KEYSTORE=target/test.keystore
    export VIBELENS_KEYSTORE_PASSWORD=for-tests-only
    [ -f "$VIBELENS_KEYSTORE" ] || keytool -genkeypair -keystore "$VIBELENS_KEYSTORE" \
        -storepass "$VIBELENS_KEYSTORE_PASSWORD" -alias vibelens \
        -keyalg EC -groupname secp256r1 -validity 10000 -dname "CN=VibeLens test" 2>/dev/null
fi
"$tools/apksigner" sign --ks "$VIBELENS_KEYSTORE" --ks-pass env:VIBELENS_KEYSTORE_PASSWORD --ks-key-alias vibelens \
    --out target/vibelens.apk "$out/aligned.apk"
"$tools/apksigner" verify --min-sdk-version $oldest target/vibelens.apk
ls -l target/vibelens.apk
