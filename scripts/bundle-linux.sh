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
#   dist/hw-info-<版本>-linux-<架构>.tar.gz
#
# 解包后把 <PREFIX> 下的内容拷到系统根目录即可安装。
# 运行需要系统中文字体（如 fonts-noto-cjk），否则界面中文显示为方块。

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

install -m 755 "$ROOT/target/$PROFILE/hw-info" "$STAGE$PREFIX/bin/hw-info"
install -m 644 "$ROOT/README.md" "$STAGE$PREFIX/share/doc/hw-info/README.md"

sed "s|@EXEC@|$PREFIX/bin/hw-info|" "$ROOT/scripts/hw-info.desktop.in" \
  > "$STAGE$PREFIX/share/applications/$DESKTOP_ID.desktop"
chmod 644 "$STAGE$PREFIX/share/applications/$DESKTOP_ID.desktop"

tar -C "$ROOT/dist" -czf "$STAGE.tar.gz" "$(basename "$STAGE")"

SIZE="$(du -h "$ROOT/target/$PROFILE/hw-info" | cut -f1)"
echo "已打包 $STAGE"
echo "可执行   $PREFIX/bin/hw-info（$SIZE）"
echo "压缩包   $STAGE.tar.gz"
