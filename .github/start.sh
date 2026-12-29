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
    # It brings nearly everything along, but not what every desktop has.
    apt-get install -y libgl1 libegl1 libgles2 libgbm1 libfontconfig1 libharfbuzz0b libfribidi0 libgmp10 fonts-dejavu-core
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

pgrep -f lm-chat > /dev/null || fail "LM Chat is not running any more."
colors=$(identify -format %k result/window.png)
echo "The window has $colors colors."
[ "$colors" -gt 40 ] || fail "The window is empty."
data=$HOME/.local/share/com.lmchat.app
[ -f "$data/lmchat.db" ] || fail "There is no database."
[ "$(stat -c %a "$data")" = 700 ] || fail "Other users can look into the data folder."
