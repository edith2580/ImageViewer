#!/usr/bin/env bash
# ImageViewer macOS 패키지: ImageViewer.app → .tar.gz · .dmg
#
#   packaging/macos/package.sh <버전> <rid: osx-arm64|osx-x64> <실행 파일> <출력 폴더>
#
# 서명 (선택, release.yml 의 비밀값):
#   MACOS_CERT_P12_BASE64 · MACOS_CERT_PASSWORD 가 있으면 Developer ID 로 서명하고,
#   APPLE_ID · APPLE_TEAM_ID · APPLE_APP_PASSWORD 도 있으면 공증(notarize)한다. 없으면 임시(ad-hoc) 서명.
# 결과: <출력 폴더>/ImageViewer-<버전>-<rid>.tar.gz, .dmg (파일 이름은 v1.x 와 같다)
set -euo pipefail

VERSION="$1"
RID="$2"
BINARY="$3"
OUT="$4"
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$OUT"
APP_DIR="$WORK/bundle/ImageViewer.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp "$BINARY" "$APP_DIR/Contents/MacOS/ImageViewer"
chmod +x "$APP_DIR/Contents/MacOS/ImageViewer"

# 시스템 라이브러리(/System/Library/, /usr/lib/) 외의 동적 라이브러리(/opt/homebrew 등)가
# 링크되면 Hardened Runtime 서명 앱에서 Team ID 불일치 또는 파일 없음으로 실행이 실패한다.
NON_SYSTEM_DYLIBS=$(otool -L "$APP_DIR/Contents/MacOS/ImageViewer" | tail -n +2 | awk '{print $1}' | grep -vE '^(/System/Library/|/usr/lib/|@rpath/|@executable_path/|@loader_path/)' || true)
if [ -n "$NON_SYSTEM_DYLIBS" ]; then
  echo "::error::macOS 바이너리에 비시스템 동적 라이브러리가 링크되어 있습니다:" >&2
  echo "$NON_SYSTEM_DYLIBS" >&2
  exit 1
fi
cp "$HERE/ImageViewer.icns" "$APP_DIR/Contents/Resources/ImageViewer.icns"
cp -R "$HERE/../../lang" "$APP_DIR/Contents/Resources/lang"
# 번들 버전은 숫자만 쓸 수 있다 (1.2.0-beta.1 → 1.2.0).
sed "s/@VERSION@/${VERSION%%[-+]*}/g" "$HERE/Info.plist.in" > "$APP_DIR/Contents/Info.plist"

SIGN_IDENTITY=""
KEYCHAIN_PATH="${RUNNER_TEMP:-$WORK}/build-$RID.keychain-db"
if [ -n "${MACOS_CERT_P12_BASE64:-}" ]; then
  trap 'security delete-keychain "$KEYCHAIN_PATH" 2>/dev/null || true; rm -rf "$WORK"' EXIT
  P12_PATH="$WORK/cert.p12"
  echo "$MACOS_CERT_P12_BASE64" | base64 --decode > "$P12_PATH"
  KEYCHAIN_PASS="temp-keychain-pass"
  security create-keychain -p "$KEYCHAIN_PASS" "$KEYCHAIN_PATH"
  security set-keychain-settings -lut 21600 "$KEYCHAIN_PATH"
  security unlock-keychain -p "$KEYCHAIN_PASS" "$KEYCHAIN_PATH"
  security import "$P12_PATH" -P "${MACOS_CERT_PASSWORD:-}" -A -t cert -f pkcs12 -k "$KEYCHAIN_PATH"
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KEYCHAIN_PASS" "$KEYCHAIN_PATH"
  security list-keychain -d user -s "$KEYCHAIN_PATH" $(security list-keychains -d user | tr -d '"')
  rm -f "$P12_PATH"
  SIGN_IDENTITY=$(security find-identity -v -p codesigning "$KEYCHAIN_PATH" | grep "Developer ID Application" | head -n1 | sed -E 's/.*"([^"]+)".*/\1/' || true)
  if [ -z "$SIGN_IDENTITY" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
    SIGN_IDENTITY=$(security find-identity -v -p codesigning "$KEYCHAIN_PATH" | grep "$APPLE_TEAM_ID" | head -n1 | sed -E 's/.*"([^"]+)".*/\1/' || true)
  fi
  echo "Using signing identity: $SIGN_IDENTITY"
fi

notarize() {
  if [ -n "$SIGN_IDENTITY" ] && [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ]; then
    xcrun notarytool submit "$1" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
    return 0
  fi
  return 1
}

if [ -n "$SIGN_IDENTITY" ]; then
  # 단일 실행 파일이라 JIT 같은 추가 권한(entitlements)은 필요 없다.
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$APP_DIR/Contents/MacOS/ImageViewer"
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$APP_DIR"
  APP_ZIP="$WORK/ImageViewer-$RID.zip"
  ditto -c -k --keepParent "$APP_DIR" "$APP_ZIP"
  if notarize "$APP_ZIP"; then
    xcrun stapler staple "$APP_DIR"
  fi
else
  codesign --force --deep --sign - "$APP_DIR"
fi

tar -czf "$OUT/ImageViewer-$VERSION-$RID.tar.gz" -C "$WORK/bundle" ImageViewer.app

DMG_STAGING="$WORK/dmg"
DMG_PATH="$OUT/ImageViewer-$VERSION-$RID.dmg"
mkdir -p "$DMG_STAGING"
cp -R "$APP_DIR" "$DMG_STAGING/"
ln -s /Applications "$DMG_STAGING/Applications"
hdiutil create -volname "ImageViewer" -srcfolder "$DMG_STAGING" -ov -format UDZO "$DMG_PATH"

if [ -n "$SIGN_IDENTITY" ]; then
  codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG_PATH"
  if notarize "$DMG_PATH"; then
    xcrun stapler staple "$DMG_PATH"
  fi
fi
ls -la "$OUT"
