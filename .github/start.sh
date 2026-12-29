#!/bin/bash
# start.sh deb|rpm|AppImage: installs the package from the folder "packages", starts LM Chat on
# a screen that only exists in memory, and checks that it draws its window and saves its data.
set -eu
# "::error::" makes GitHub show the reason on the page of the run.
fail() { echo "::error::$1"; exit 1; }
package=$(ls "$PWD"/packages/*."$1")
export HOME=/tmp/home
mkdir -p "$HOME" result

if [ "$1" = rpm ]; then
  dnf install -y "$package" xorg-x11-server-Xvfb dbus-daemon ImageMagick procps-ng
else
  export DEBIAN_FRONTEND=noninteractive
  apt-get update
  apt-get install -y xvfb dbus-x11 imagemagick procps
fi
case $1 in
  deb) apt-get install -y "$package" ;;
  AppImage)
    # AppImages leave out libraries that every desktop has. These are the ones on their list
    # that Ubuntu Desktop 24.04, 26.04 and 26.10 all come with.
    apt-get install -y libasound2t64 libcom-err2 libdrm2 libegl1 libexpat1 libfontconfig1 libfreetype6 libfribidi0 \
      libgbm1 libgcc-s1 libgl1 libgles2 libgmp10 libgpg-error0 libharfbuzz0b libice6 libpipewire-0.3-0t64 libsm6 \
      libstdc++6 libusb-1.0-0 libuuid1 libwayland-client0 libx11-6 libx11-xcb1 libxcb-dri3-0 libxcb1 zlib1g fonts-dejavu-core
    chmod +x "$package"
    ;;
esac

start=(lm-chat)
[ "$1" = AppImage ] && start=("$package" --appimage-extract-and-run)
Xvfb :9 -screen 0 1280x800x24 > /dev/null 2>&1 &
export DISPLAY=:9
sleep 2
dbus-run-session -- "${start[@]}" > result/output.txt 2>&1 &
sleep 25
import -window root result/window.png
cat result/output.txt

if ! pgrep -f lm-chat > /dev/null; then
  if [ "$1" = AppImage ]; then
    echo "Libraries that were not found:"
    "$package" --appimage-extract > /dev/null
    export LD_LIBRARY_PATH="$PWD/squashfs-root/usr/lib:$PWD/squashfs-root/usr/lib/x86_64-linux-gnu"
    find squashfs-root -type f \( -name '*.so*' -o -path '*/bin/*' \) -exec ldd {} + 2> /dev/null | grep 'not found' | sort -u || true
  fi
  fail "LM Chat is not running any more."
fi
colors=$(identify -format %k result/window.png)
echo "The window has $colors colors."
[ "$colors" -gt 40 ] || fail "The window is empty."
data=$HOME/.local/share/com.lmchat.app
[ -f "$data/lmchat.db" ] || fail "There is no database."
[ "$(stat -c %a "$data")" = 700 ] || fail "Other users can look into the data folder."
