#!/usr/bin/env bash
# Build both apps, sign them, and publish the GitHub release that the apps update from.
#
#   scripts/release.sh notes.md             build, sign, publish v<version> with notes.md as its text
#   PUBLISH=0 scripts/release.sh notes.md   build and sign only, into dist/release
#
# The version comes from apps/app/src-tauri/tauri.conf.json: raise it (and Cargo.toml, package.json)
# and push the code to the repo first, so the release tag points at it.
#
# Needs Rust, Bun, the GitHub CLI (logged in), and for Android: JAVA_HOME, ANDROID_HOME, NDK_HOME.
# Signing keys, kept outside the repo in $BUNC_KEYS (default: ~/BunConnect-signing):
#   bunconnect-release.jks + keystore-password.txt   the APK key (Android only installs updates signed with it)
#   updater.key + updater-password.txt               signs PC updates (its public key is in tauri.conf.json)
set -eo pipefail
cd "$(dirname "$0")/.."
NOTES=${1:?usage: scripts/release.sh notes.md}
KEYS=${BUNC_KEYS:-${USERPROFILE:-$HOME}/BunConnect-signing}
REPO=${BUNC_REPO:-riteshintro/BunConnect}
VER=$(bun -e 'console.log(require("./apps/app/src-tauri/tauri.conf.json").version)')
OUT=dist/release
mkdir -p "$OUT"
echo "Bun Connect $VER"

# Windows installer, plus its .sig for the updater.
TAURI_SIGNING_PRIVATE_KEY=$(cat "$KEYS/updater.key") \
TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$(cat "$KEYS/updater-password.txt") \
  bash -c 'cd apps/app && bunx tauri build'
SETUP="target/release/bundle/nsis/Bun Connect_${VER}_x64-setup.exe"
cp "$SETUP" "$OUT/Bun-Connect-Setup-x64.exe"

# Android APK (64-bit ARM), aligned and signed with the release key.
(cd apps/app && bunx tauri android build --apk --target aarch64)
(cd apps/app/src-tauri/gen/android && ./gradlew --stop >/dev/null 2>&1) || true
BT=$(ls -d "$ANDROID_HOME"/build-tools/* | tail -1)
SIGNER="$BT/apksigner"; [ -f "$SIGNER.bat" ] && SIGNER="$SIGNER.bat"
APK=apps/app/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk
"$BT/zipalign" -p -f 4 "$APK" "$OUT/aligned.apk"
PATH="$(cygpath -u "$JAVA_HOME" 2>/dev/null || echo "$JAVA_HOME")/bin:$PATH" "$SIGNER" sign \
  --ks "$KEYS/bunconnect-release.jks" --ks-pass file:"$KEYS/keystore-password.txt" --ks-key-alias bunconnect \
  --out "$OUT/Bun-Connect-Android-arm64.apk" "$OUT/aligned.apk"
rm -f "$OUT/aligned.apk" "$OUT/Bun-Connect-Android-arm64.apk.idsig"

# latest.json: what both apps read to find a new version.
URL=https://github.com/$REPO/releases/download/v$VER
VER="$VER" URL="$URL" REPO="$REPO" SIG="$(cat "$SETUP.sig")" bun -e '
  const { VER, URL, REPO, SIG } = process.env;
  const win = { signature: SIG, url: `${URL}/Bun-Connect-Setup-x64.exe` };
  console.log(JSON.stringify({
    version: VER,
    notes: `https://github.com/${REPO}/releases/tag/v${VER}`,
    pub_date: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
    platforms: { "windows-x86_64": win, "windows-x86_64-nsis": win },
    android: { url: `${URL}/Bun-Connect-Android-arm64.apk` },
  }, null, 2));
' > "$OUT/latest.json"

(cd "$OUT" && sha256sum Bun-Connect-Setup-x64.exe Bun-Connect-Android-arm64.apk > SHA256SUMS.txt)
{ cat "$NOTES"; printf '\n## SHA-256\n\n```\n'; cat "$OUT/SHA256SUMS.txt"; printf '```\n'; } > "$OUT/notes.md"
ls -la "$OUT"

[ "${PUBLISH:-1}" = 1 ] || exit 0
gh release create "v$VER" --repo "$REPO" --title "Bun Connect $VER" --notes-file "$OUT/notes.md" \
  "$OUT/Bun-Connect-Setup-x64.exe" "$OUT/Bun-Connect-Android-arm64.apk" "$OUT/SHA256SUMS.txt" "$OUT/latest.json"
