#!/usr/bin/env bash
# ImageViewer Linux 패키지: .tar.gz · .AppImage
#
#   packaging/linux/package.sh <버전> <rid: linux-x64|linux-arm64> <실행 파일> <출력 폴더>
#
# appimagetool 은 APPIMAGETOOL 환경 변수의 경로를 쓰고, 없으면 내려받는다.
# 결과: <출력 폴더>/ImageViewer-<버전>-<rid>.tar.gz, .AppImage (파일 이름은 v1.x 와 같다)
set -euo pipefail

VERSION="$1"
RID="$2"
BINARY="$3"
OUT="$4"
HERE="$(cd "$(dirname "$0")" && pwd)"
ASSETS="$HERE/../../crates/iv-app/assets"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

case "$RID" in
  linux-x64) APPIMAGE_ARCH="x86_64" ;;
  linux-arm64) APPIMAGE_ARCH="aarch64" ;;
  *) echo "알 수 없는 rid: $RID" >&2; exit 1 ;;
esac

mkdir -p "$OUT"

# tar.gz: 실행 파일 + 언어 폴더 (v1.x(C# 판)는 게시 폴더 전체였다)
mkdir -p "$WORK/tar"
cp "$BINARY" "$WORK/tar/ImageViewer"
chmod +x "$WORK/tar/ImageViewer"
# 언어 파일: 실행 파일 옆 lang 폴더에 언어 파일(.json)을 넣으면 언어 목록에 나타난다.
cp -R "$HERE/../../lang" "$WORK/tar/lang"
tar -czf "$OUT/ImageViewer-$VERSION-$RID.tar.gz" -C "$WORK/tar" .

# AppImage
APPDIR="$WORK/ImageViewer.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/256x256/apps"
cp "$BINARY" "$APPDIR/usr/bin/ImageViewer"
chmod +x "$APPDIR/usr/bin/ImageViewer"
cp -R "$HERE/../../lang" "$APPDIR/usr/bin/lang"
cp "$ASSETS/ImageViewer.png" "$APPDIR/ImageViewer.png"
cp "$ASSETS/ImageViewer.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/ImageViewer.png"
ln -sf ImageViewer.png "$APPDIR/.DirIcon"
cp "$HERE/ImageViewer.desktop" "$APPDIR/ImageViewer.desktop"
cp "$HERE/ImageViewer.desktop" "$APPDIR/usr/share/applications/ImageViewer.desktop"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/ImageViewer" "$@"
EOF
chmod +x "$APPDIR/AppRun"

APPIMAGETOOL="${APPIMAGETOOL:-}"
if [ -z "$APPIMAGETOOL" ]; then
  # appimagetool 은 x86_64 · aarch64 판이 따로 있다 (만드는 기계의 아키텍처).
  HOST_ARCH="$(uname -m)"
  APPIMAGETOOL="$WORK/appimagetool-$HOST_ARCH.AppImage"
  curl -fSL -o "$APPIMAGETOOL" \
    "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$HOST_ARCH.AppImage"
  chmod +x "$APPIMAGETOOL"
fi

APPIMAGE_OUT="$OUT/ImageViewer-$VERSION-$RID.AppImage"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$APPIMAGE_ARCH" "$APPIMAGETOOL" --no-appstream "$APPDIR" "$APPIMAGE_OUT"
chmod +x "$APPIMAGE_OUT"
ls -la "$OUT"
