#!/bin/sh
# Usage: scripts/conferir-nomes.sh [-p NAME]... PROGRAM...
# Fails if a built program has the name of a KOEMA_ variable that is not one of the settings below: the
# tests point the programs at files, servers and programs of their own through variables that exist only
# with the crates' `test-server` feature, and none may be in what ships. A program that is not there or
# is empty fails too, and so does a step of the reading that fails. -p permits one name more, whole, for
# the programs given: a package whose own program has settings of its own says each one. The check() of
# the packages runs it from the root of the source.
#
# The compiler puts texts side by side with nothing between them, so a name may come glued to its
# neighbours (KOEMA_LOCALE_DIRS, KOEMA_COMP_SOCKETKOEMA_PASTA). Each KOEMA_ starts a name of its own, and
# the sources say where it ends: it is the longest name written between quotes in crates/ that the text
# begins with. A text that begins with none of them is judged whole.
set -eu
export LC_ALL=C

# Every name here was looked at: settings and debugging aids of the programs, and what Wayland's
# generator calls the interfaces of the Koema's protocol. A new one is written here by hand.
allowed='KOEMA_COMP_SOCKET KOEMA_COMP_DIRECT_SCANOUT KOEMA_COMP_DEBUG_FRAMES KOEMA_COMP_NO_EXPLICIT_SYNC
KOEMA_COMP_DRAW_POINTER KOEMA_COMP_BUFFER_KINDS KOEMA_LOCALE_DIR'
interfaces='KOEMA_EFFECTS_MANAGER_V1_INTERFACE KOEMA_SHELL_V1_INTERFACE KOEMA_SURFACE_EFFECTS_V1_INTERFACE
KOEMA_TOPLEVEL_CAPTURE_V1_INTERFACE'

while [ "${1:-}" = -p ] && [ $# -gt 1 ]; do
    printf '%s\n' "$2" | grep -qxE 'KOEMA_[A-Z0-9_]+' || { echo "conferir-nomes: -p $2: not a whole name" >&2; exit 2; }
    allowed="$allowed $2"
    shift 2
done
[ $# -gt 0 ] || { echo "usage: conferir-nomes.sh [-p NAME]... PROGRAM..." >&2; exit 2; }

# each step writes a file and is looked at by itself: a pipe tells only of its last command
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
crates=$(dirname "$0")/../crates
grep -rhoE --include='*.rs' '"KOEMA_[A-Z0-9_]+' "$crates" > "$work/quoted" && tr -d '"' < "$work/quoted" > "$work/names" &&
    sources=$(sort -u "$work/names") && [ -n "$sources" ] ||
    { echo "conferir-nomes: the names in the sources of $crates were not read" >&2; exit 1; }

status=0
for program in "$@"; do
    if [ ! -f "$program" ] || [ ! -r "$program" ]; then
        echo "conferir-nomes: $program is not there" >&2
        status=1
        continue
    fi
    if [ ! -s "$program" ]; then
        echo "conferir-nomes: $program is empty" >&2
        status=1
        continue
    fi
    # every byte that cannot be in a name ends one
    if ! { tr -c 'A-Z0-9_' '\n' < "$program" > "$work/words" &&
        sed -n '/KOEMA_/{s/KOEMA_/\n&/g;p}' "$work/words" > "$work/split" && sort -u "$work/split" > "$work/found"; }; then
        echo "conferir-nomes: $program was not read" >&2
        status=1
        continue
    fi
    awk -v program="$program" -v allowed="$allowed" -v interfaces="$interfaces" -v sources="$sources" '
            BEGIN {
                n = split(allowed, a); for (i = 1; i <= n; i++) ok[a[i]]
                m = split(interfaces, w); for (i = 1; i <= m; i++) { ok[w[i]]; known[w[i]] }
                n = split(sources, s); for (i = 1; i <= n; i++) known[s[i]]
            }
            !/^KOEMA_/ { next }
            {
                name = ""
                for (k in known) if (index($0, k) == 1 && length(k) > length(name)) name = k
                if (name == "") name = $0
                if (!(name in ok) && !(name in said)) {
                    said[name]
                    print "conferir-nomes: " program ": " name " is not a setting of a program that ships" > "/dev/stderr"
                    bad = 1
                }
            }
            END { exit bad }' "$work/found" || status=1
done
exit $status
