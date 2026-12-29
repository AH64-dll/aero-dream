#!/usr/bin/env bash
# Installs Aero Engine on Linux for the person who runs it, and gets what it needs:
#   curl -fsSLO https://github.com/AH64-dll/aero-dream/releases/latest/download/install.sh && bash install.sh
# or, with the archive next to it or unpacked: bash install.sh [ARCHIVE] [--yes]. `bash install.sh --remove` takes it away.
set -euo pipefail
home=${XDG_DATA_HOME:-$HOME/.local/share}/aero-engine bin=$HOME/.local/bin
from=https://github.com/AH64-dll/aero-dream/releases/latest/download/AeroEngine-linux.tar.gz
yes= archive=
for word in "$@"; do
    case $word in
    --yes) yes=1 ;;
    --remove)
        [ -f "$home/MADE-BY-INSTALL.txt" ] || { echo "no Aero Engine in $home"; exit 1; }
        rm -rf "$home"; for p in aero aero-run aero-editor; do [ -L "$bin/$p" ] && rm "$bin/$p"; done
        echo "Aero Engine is gone. Your games, Rust and the packages of your system stay."; exit ;;
    *) archive=$word ;;
    esac
done
ask() { [ -n "$yes" ] && return; local a; read -rp "$1 [Y/n] " a </dev/tty; [[ $a != [nN]* ]]; }

[ "$(uname -sm)" = "Linux x86_64" ] || { echo "This is for Linux on 64-bit Intel and AMD processors."; exit 1; }
grep -qw avx2 /proc/cpuinfo || { echo "The processor needs AVX2."; exit 1; }
if [ -e "$home" ] && [ ! -f "$home/MADE-BY-INSTALL.txt" ]; then echo "$home holds something else."; exit 1; fi

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
if [ -z "$archive" ]; then
    archive=$work/aero.tar.gz
    echo "Downloading the engine ..."; curl -fL --proto =https --progress-bar -o "$archive" "$from"
fi
mkdir "$work/new"; tar -xzf "$archive" -C "$work/new" --strip-components=1
[ -x "$work/new/bin/aero" ] || { echo "$archive isn't Aero Engine."; exit 1; }
echo "Made by scripts/install.sh, which may remove it: bash install.sh --remove" >"$work/new/MADE-BY-INSTALL.txt"
rm -rf "$home"; mkdir -p "$(dirname "$home")" "$bin"; mv "$work/new" "$home"
for p in aero aero-run aero-editor; do [ -x "$home/bin/$p" ] && ln -sf "$home/bin/$p" "$bin/$p"; done

# Rust compiles the code of games.
if ! command -v cargo >/dev/null && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
    if ask "Rust is missing. Get it from https://rustup.rs?"; then
        curl -fsSL --proto =https https://sh.rustup.rs -o "$work/rustup.sh"; sh "$work/rustup.sh" -y --profile minimal
    fi
fi

# The rest comes from the system. Only what is missing is asked for.
has_library() { { /sbin/ldconfig -p 2>/dev/null || ldconfig -p; } | grep -q "$1"; }
lacks=()
has_library libvulkan.so.1 || lacks+=(vulkan)
has_library libSDL2-2.0.so.0 || lacks+=(sdl)
command -v cc >/dev/null || lacks+=(cc)
command -v ffmpeg >/dev/null || lacks+=(ffmpeg)
python3 -c 'import numpy, cv2' 2>/dev/null || lacks+=(python)
if [ ${#lacks[@]} -gt 0 ]; then
    if command -v apt-get >/dev/null; then
        get="sudo apt-get install -y"; declare -A name=([vulkan]="libvulkan1 mesa-vulkan-drivers" [sdl]=libsdl2-2.0-0 [cc]=gcc [ffmpeg]=ffmpeg [python]="python3-numpy python3-opencv")
    elif command -v dnf >/dev/null; then
        get="sudo dnf install -y"; declare -A name=([vulkan]="vulkan-loader mesa-vulkan-drivers" [sdl]=SDL2 [cc]=gcc [ffmpeg]=ffmpeg-free [python]="python3-numpy python3-opencv")
    elif command -v pacman >/dev/null; then
        get="sudo pacman -S --needed --noconfirm"; declare -A name=([vulkan]=vulkan-icd-loader [sdl]=sdl2 [cc]=gcc [ffmpeg]=ffmpeg [python]="python-numpy python-opencv")
    else
        get=
    fi
    if [ -z "$get" ]; then
        echo "Get these with your system's own tool: ${lacks[*]}"
    else
        all=(); for one in "${lacks[@]}"; do read -ra some <<<"${name[$one]}"; all+=("${some[@]}"); done
        echo "Still missing: $get ${all[*]}"
        if ask "Run that now?"; then $get "${all[@]}" || echo "That didn't work. Run it yourself: $get ${all[*]}"; fi
    fi
fi
echo; echo "Aero Engine is in $home. Open a new terminal and write:"; echo; echo "  aero new my-game"; echo "  aero play my-game"
[[ :$PATH: == *":$bin:"* ]] || echo "If it isn't found, put $bin into your PATH."
