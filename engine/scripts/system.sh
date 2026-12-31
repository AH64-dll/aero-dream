# What differs between Linux and Git Bash on Windows, for the other scripts: `. scripts/system.sh`, from engine/.
# AERO_VALIDATE= (empty) leaves out Vulkan's validation layer, for machines that don't have it.
case "$(uname -s)" in
MINGW* | MSYS*)
    is_windows=1
    USER=${USER:-$USERNAME}
    python3() { python "$@"; }
    # Programs get paths that begin with a drive.
    temp() { cygpath -m "$(mktemp -d "${TMPDIR:-/tmp}/aero-$1.XXXXXX")"; }
    # The layer comes with the Vulkan SDK, which few people have.
    [ -n "${VULKAN_SDK:-}${VK_LAYER_PATH:-}${VK_ADD_LAYER_PATH:-}" ] || : "${AERO_VALIDATE=}"
    ;;
*)
    is_windows=
    # Containers and services often start without it.
    USER=${USER:-$(id -un)}
    temp() { mktemp -d "${TMPDIR:-/tmp}/aero-$1.XXXXXX"; }
    ;;
esac
validate=${AERO_VALIDATE---validate}
# Waits until the game in a folder answers, or its program (by its number) has ended.
answers() {
    local _
    for _ in {1..200}; do
        [ -e "$1/.aero/live" ] && return
        [ -z "${2:-}" ] || kill -0 "$2" 2>/dev/null || return 1
        sleep .1
    done
    return 1
}
