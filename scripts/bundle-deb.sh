#!/usr/bin/env bash
set -euo pipefail
umask 022

# 构建 Debian 包：可执行文件 + 桌面入口 + 图标 + 文档。
#
# 用法：
#   ./scripts/bundle-deb.sh
#   ./scripts/bundle-deb.sh --install               # 打完直接 apt 安装/升级
#   DEB_VERSION=0.1.16-2 ./scripts/bundle-deb.sh   # 自己指定 Debian 版本号
#   MAINTAINER="张三 <a@b.c>" ./scripts/bundle-deb.sh
#   PROFILE=debug ./scripts/bundle-deb.sh          # debug 构建，仅自测
#
# 产物：dist/hw-info_<版本>-1_<架构>.deb
# 构建只需要 dpkg-deb（dpkg-shlibdeps 用来算依赖），不需要 root；
# 安装用 sudo apt install ./dist/hw-info_<版本>-1_<架构>.deb。
#
# 注意：双击 .deb 不会升级已装版本。桌面环境默认交给「应用中心」，它按包名
# 判断，看到同名包已安装就不再提供任何动作（不比对版本，也没有「更新」入口）。
# 升级必须走 apt（它按版本比较，新的就升、相同就跳过），也就是 --install 做的事。
#
# 运行需要系统中文字体（如 fonts-noto-cjk），否则界面中文显示为方块，
# 因此把它放进了 Recommends；内存条授权走 polkit，Debian 12 / Ubuntu 24 起
# pkexec 是单独的包（更早的发行版在 policykit-1 里），所以两者都列成备选。

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

DO_INSTALL=0
for arg in "$@"; do
  case "$arg" in
    --install|-i) DO_INSTALL=1 ;;
    -h|--help) sed -n '5,20p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "未知参数：$arg（可用：--install）" >&2; exit 2 ;;
  esac
done

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "bundle-deb.sh 需要在 Linux 上运行" >&2
  exit 1
fi
if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "找不到 dpkg-deb，请先安装 dpkg" >&2
  exit 1
fi

PKG="hw-info"
DESKTOP_ID="com.hwinfo.HardwareInfo"
PROFILE="${PROFILE:-release}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
if [[ -z "$VERSION" ]]; then
  echo "Cargo.toml 里读不到版本号" >&2
  exit 1
fi
# Debian 版本是「上游版本-修订号」，可用 DEB_VERSION 覆盖（例如重打包但不改代码）。
DEB_VERSION="${DEB_VERSION:-$VERSION-1}"
ARCH="$(dpkg --print-architecture)"
MAINTAINER="${MAINTAINER:-$(git log -1 --format='%an <%ae>' 2>/dev/null || true)}"
MAINTAINER="${MAINTAINER:-hw-info contributors <noreply@example.com>}"
HOMEPAGE="$(git config --get remote.origin.url 2>/dev/null \
  | sed -E 's#^git@([^:]+):#https://\1/#; s#\.git$##' || true)"
HOMEPAGE="${HOMEPAGE:-https://gitee.com/1099764422/hw-info}"
STAGE="$ROOT/dist/.deb-stage"
OUT="$ROOT/dist/${PKG}_${DEB_VERSION}_${ARCH}.deb"

if [[ "$PROFILE" == "release" ]]; then
  cargo build --release
else
  cargo build
fi

rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/256x256/apps" \
  "$STAGE/usr/share/doc/$PKG"

install -m 755 "$ROOT/target/$PROFILE/hw-info" "$STAGE/usr/bin/hw-info"
install -m 644 "$ROOT/README.md" "$STAGE/usr/share/doc/$PKG/README.md"

# 图标由 src/icon.rs 的像素算法生成（`cargo test -- --ignored` 可重新导出），
# 没有它时桌面入口退回系统主题里的通用图标。
ICON="computer"
if [[ -f "$ROOT/assets/icon.png" ]]; then
  install -m 644 "$ROOT/assets/icon.png" \
    "$STAGE/usr/share/icons/hicolor/256x256/apps/$DESKTOP_ID.png"
  ICON="$DESKTOP_ID"
fi
sed -e "s|@EXEC@|hw-info|" -e "s|@ICON@|$ICON|" "$ROOT/scripts/hw-info.desktop.in" \
  > "$STAGE/usr/share/applications/$DESKTOP_ID.desktop"
chmod 644 "$STAGE/usr/share/applications/$DESKTOP_ID.desktop"

# 图形与字体库是 dlopen 加载的（winit 的 X11 / Wayland 后端、fontconfig），
# 不会出现在 ELF 的 NEEDED 里，dpkg-shlibdeps 看不到，必须手写。
# 名字取自二进制里的 .so 字符串，别凭印象加减。
DLOPEN_LIBS="libfontconfig1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0"

SHLIBS=""
if command -v dpkg-shlibdeps >/dev/null 2>&1; then
  SHLIB_DIR="$(mktemp -d)"
  mkdir -p "$SHLIB_DIR/debian"
  printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' "$PKG" "$PKG" \
    > "$SHLIB_DIR/debian/control"
  if SHLIB_OUT="$(cd "$SHLIB_DIR" && dpkg-shlibdeps -O -e"$STAGE/usr/bin/hw-info" 2>/dev/null)"; then
    SHLIBS="$(printf '%s\n' "$SHLIB_OUT" | sed -n 's/^shlibs:Depends=//p' | head -1)"
  fi
  rm -rf "$SHLIB_DIR"
fi
if [[ -z "$SHLIBS" ]]; then
  # 没有 dpkg-shlibdeps 时给出的下限：这两个是 ELF 直接依赖的。
  SHLIBS="libc6, libgcc-s1"
fi
SHLIBS="$SHLIBS, $DLOPEN_LIBS"

INSTALLED_SIZE="$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)"

cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: $PKG
Version: $DEB_VERSION
Architecture: $ARCH
Maintainer: $MAINTAINER
Installed-Size: $INSTALLED_SIZE
Depends: $SHLIBS
Recommends: fonts-noto-cjk, pkexec | policykit-1
Section: utils
Priority: optional
Homepage: $HOMEPAGE
Description: hardware and system information viewer built with CPUI
 Shows the CPU, memory modules, disks, GPUs, monitors, audio devices,
 network adapters and battery of the local machine, plus a live overview
 page. Linux support reads sysfs/procfs only, so it keeps working across
 distributions, containers and virtual machines.
 .
 Memory module details come from the SMBIOS table, which is root-only; the
 package ships a polkit-backed mode (hw-info --dump-dmi) that re-reads it
 once after an authorization prompt. Chinese text needs a CJK font such as
 fonts-noto-cjk.
CONTROL

# 许可证：仓库现在没有 LICENSE 文件，按「保留所有权利」写；将来放了 LICENSE
# 就原样装进 doc 目录并在 copyright 里指向它，不猜 SPDX 标识。
LICENSE_NAME=""
for candidate in LICENSE LICENSE.md COPYING; do
  if [[ -f "$ROOT/$candidate" ]]; then
    LICENSE_NAME="$candidate"
    break
  fi
done

COPYRIGHT_AUTHOR="$(printf '%s' "$MAINTAINER" | sed -E 's/[[:space:]]*<.*$//')"
{
  printf 'Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n'
  printf 'Upstream-Name: hw-info\n'
  printf 'Source: %s\n' "$HOMEPAGE"
  printf '\n'
  printf 'Files: *\n'
  printf 'Copyright: %s %s\n' "$(date +%Y)" "$COPYRIGHT_AUTHOR"
  if [[ -n "$LICENSE_NAME" ]]; then
    printf 'License: custom\n'
    printf ' The complete license text is shipped with this package as\n'
    printf ' /usr/share/doc/%s/%s.\n' "$PKG" "$LICENSE_NAME"
  else
    printf 'License: proprietary\n'
    printf ' No license file is shipped with the upstream source; all rights are\n'
    printf ' reserved by the copyright holder. Redistribution, modification or\n'
    printf ' commercial use requires permission from the author.\n'
  fi
} > "$STAGE/usr/share/doc/$PKG/copyright"
if [[ -n "$LICENSE_NAME" ]]; then
  install -m 644 "$ROOT/$LICENSE_NAME" "$STAGE/usr/share/doc/$PKG/$LICENSE_NAME"
fi

{
  printf '%s (%s) unstable; urgency=medium\n\n' "$PKG" "$DEB_VERSION"
  printf '  * Upstream release %s.\n\n' "$VERSION"
  printf ' -- %s  %s\n' "$MAINTAINER" "$(date -R)"
} | gzip -9n > "$STAGE/usr/share/doc/$PKG/changelog.Debian.gz"

# 装完 / 卸完刷新桌面数据库与图标缓存：directories 里没有 .desktop 时
# update-desktop-database 会报错，所以两个命令都只在存在时执行。
write_maintainer_script() {
  cat > "$STAGE/DEBIAN/$1" <<'SCRIPT'
#!/bin/sh
set -e
if [ "$1" != "abort-upgrade" ] && [ "$1" != "abort-remove" ] && [ "$1" != "abort-deconfigure" ]; then
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
  fi
fi
exit 0
SCRIPT
  chmod 755 "$STAGE/DEBIAN/$1"
}
write_maintainer_script postinst
write_maintainer_script postrm

(
  cd "$STAGE"
  find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums
  chmod 644 DEBIAN/md5sums
)

dpkg-deb --root-owner-group -Zxz -z9 --build "$STAGE" "$OUT" >/dev/null
rm -rf "$STAGE"

SIZE="$(du -h "$OUT" | cut -f1)"
echo "已打包 $OUT"
echo "版本     $DEB_VERSION（$ARCH）"
echo "体积     $SIZE"
echo "安装     sudo apt install $OUT"
echo "卸载     sudo apt remove $PKG"

if [[ "$DO_INSTALL" == 1 ]]; then
  echo
  # apt 平时用无特权用户 _apt 读安装包；dist/ 在 $HOME 下（常见 0750），_apt 进不去，
  # 于是它会「脱离沙盒、提权为 root」读文件并打一条 `pkgAcquire::Run (13: 权限不够)`
  # 的提示。先拷到 /tmp 再装，这条提示就不会出现。
  TMPDIR_DEB="$(mktemp -d)"
  chmod 755 "$TMPDIR_DEB"   # mktemp 给的是 0700，_apt 需要能穿过去
  cp "$OUT" "$TMPDIR_DEB/"
  TMP_DEB="$TMPDIR_DEB/$(basename "$OUT")"
  chmod 644 "$TMP_DEB"
  trap 'rm -rf "$TMPDIR_DEB"' EXIT

  if [[ "$(id -u)" == 0 ]]; then
    apt-get install -y "$TMP_DEB"
  elif command -v sudo >/dev/null 2>&1; then
    sudo apt-get install -y "$TMP_DEB"
  else
    echo "没有 sudo，无法自动安装；请手动运行：apt-get install $OUT" >&2
    exit 1
  fi
fi
