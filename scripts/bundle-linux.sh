#!/usr/bin/env bash
set -euo pipefail

# 构建 Linux 分发包：可执行文件 + 桌面入口 + 说明。
#
# 用法：
#   ./scripts/bundle-linux.sh
#   PREFIX=/usr/local ./scripts/bundle-linux.sh
#   PROFILE=debug ./scripts/bundle-linux.sh
#
# 产物：
#   dist/hw-info-<版本>-linux-<架构>/<PREFIX>/bin/hw-info
#   dist/hw-info-<版本>-linux-<架构>/<PREFIX>/share/applications/com.hwinfo.HardwareInfo.desktop
#   dist/hw-info-<版本>-linux-<架构>/<PREFIX>/share/icons/hicolor/256x256/apps/com.hwinfo.HardwareInfo.png
#   dist/hw-info-<版本>-linux-<架构>.tar.gz
#
# 解包后把 <PREFIX> 下的内容拷到系统根目录即可安装。
# 运行需要系统中文字体（如 fonts-noto-cjk），否则界面中文显示为方块。
# 想装成 Debian 包用 ./scripts/bundle-deb.sh，不必走这个脚本。

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "bundle-linux.sh 需要在 Linux 上运行" >&2
  exit 1
fi

PREFIX="${PREFIX:-/usr}"
PROFILE="${PROFILE:-release}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"
STAGE="$ROOT/dist/hw-info-$VERSION-linux-$ARCH"
DESKTOP_ID="com.hwinfo.HardwareInfo"

if [[ "$PROFILE" == "release" ]]; then
  cargo build --release
else
  cargo build
fi

rm -rf "$STAGE"
mkdir -p "$STAGE$PREFIX/bin"
mkdir -p "$STAGE$PREFIX/share/applications"
mkdir -p "$STAGE$PREFIX/share/doc/hw-info"
mkdir -p "$STAGE$PREFIX/share/icons/hicolor/256x256/apps"

install -m 755 "$ROOT/target/$PROFILE/hw-info" "$STAGE$PREFIX/bin/hw-info"
install -m 644 "$ROOT/README.md" "$STAGE$PREFIX/share/doc/hw-info/README.md"

# 图标由 src/icon.rs 的像素算法生成：没有 assets/icon.png 时退回系统主题里的通用图标。
ICON="$DESKTOP_ID"
if [[ -f "$ROOT/assets/icon.png" ]]; then
  install -m 644 "$ROOT/assets/icon.png" \
    "$STAGE$PREFIX/share/icons/hicolor/256x256/apps/$DESKTOP_ID.png"
else
  ICON="computer"
fi

sed -e "s|@EXEC@|$PREFIX/bin/hw-info|" -e "s|@ICON@|$ICON|" \
  "$ROOT/scripts/hw-info.desktop.in" \
  > "$STAGE$PREFIX/share/applications/$DESKTOP_ID.desktop"
chmod 644 "$STAGE$PREFIX/share/applications/$DESKTOP_ID.desktop"

tar -C "$ROOT/dist" -czf "$STAGE.tar.gz" "$(basename "$STAGE")"

SIZE="$(du -h "$ROOT/target/$PROFILE/hw-info" | cut -f1)"
echo "已打包 $STAGE"
echo "可执行   $PREFIX/bin/hw-info（$SIZE）"
echo "压缩包   $STAGE.tar.gz"
echo "Debian 包可另用 ./scripts/bundle-deb.sh 生成"
