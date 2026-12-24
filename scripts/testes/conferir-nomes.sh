#!/bin/sh
# scripts/conferir-nomes.sh, on files made up here that stand for built programs. Builds nothing.
set -eu
check=$(cd "$(dirname "$0")/.." && pwd)/conferir-nomes.sh
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
fail() { echo "FAIL: $1" >&2; exit 1; }
# shellcheck disable=SC2059 # the \0 of the text are for printf
program() { printf "$1" > "$t/program"; } # the text of a program, with \0 and the like
passes() { program "$1"; "$check" "$t/program" 2> "$t/said" || fail "refused: $1: $(cat "$t/said")"; }
refuses() { # TEXT NAME: refused, and the name is told
    program "$1"
    ! "$check" "$t/program" 2> "$t/said" || fail "passed: $1"
    grep -qF ": $2 is not a setting" "$t/said" || fail "$1: $(cat "$t/said")"
}

passes 'nothing of the kind\0'
passes 'KOEMA_COMP_SOCKET\0KOEMA_LOCALE_DIR\0'
# glued to what the compiler put beside it
passes 'abcKOEMA_COMP_SOCKETKnext'
passes 'ABCKOEMA_LOCALE_DIRSome'
passes 'KOEMA_LOCALE_DIR_NET_WM'
passes 'KOEMA_COMP_SOCKETKOEMA_LOCALE_DIRKOEMA_COMP_DEBUG_FRAMES'
# a symbol of the generated protocol, with the length of the next part after it
passes '_ZN5proto24KOEMA_SHELL_V1_INTERFACE17habc'

refuses 'KOEMA_PW_DUMP\0' KOEMA_PW_DUMP
refuses 'KOEMA_COMP_SOCKETKOEMA_PW_DUMPpw-dump' KOEMA_PW_DUMP
refuses 'KOEMA_LOCALE_DIRSOMEKOEMA_PW_DUMPSOME' KOEMA_PW_DUMP
refuses 'KOEMA_PW_DUMPWL_OUTPUT_V1_INTERFACE' KOEMA_PW_DUMP
# a name no source has, and one of a family of which only some names are settings
refuses 'KOEMA_SOMETHING_NEW\0' KOEMA_SOMETHING_NEW
refuses 'KOEMA_COMP_SOMETHING_NEW\0' KOEMA_COMP_SOMETHING_NEW
refuses 'KOEMA_HW_SYS\0' KOEMA_HW_SYS

# a program that is not there fails, also beside one that is right; so does no program at all
program 'KOEMA_LOCALE_DIR'
! "$check" "$t/program" "$t/absent" 2> "$t/said" || fail "a missing program passed"
grep -qF "$t/absent is not there" "$t/said" || fail "missing: $(cat "$t/said")"
! "$check" 2> /dev/null || fail "no program passed"

# an empty program is a build that went wrong, not one with no names
: > "$t/program"
! "$check" "$t/program" 2> "$t/said" || fail "an empty program passed"
grep -qF "$t/program is empty" "$t/said" || fail "empty: $(cat "$t/said")"

# a package permits its own names one by one: that one, whole, and no other
program 'KOEMA_HW_SYS\0KOEMA_HW_IDS\0'
"$check" -p KOEMA_HW_SYS -p KOEMA_HW_IDS "$t/program" || fail "the names permitted were refused"
! "$check" -p KOEMA_HW_SYS "$t/program" 2> "$t/said" || fail "a name nobody permitted passed"
grep -qF ": KOEMA_HW_IDS is not a setting" "$t/said" || fail "one permitted: $(cat "$t/said")"
for name in 'KOEMA_HW_*' 'KOEMA_' 'HW_SYS' ''; do
    ! "$check" -p "$name" "$t/program" 2> /dev/null || fail "permitted: '$name'"
done
! "$check" -p KOEMA_HW_SYS 2> /dev/null || fail "no program, with a name permitted, passed"

# a step of the reading that fails, with nothing said by the ones after it, is no "nothing found"
program 'KOEMA_LOCALE_DIR'
mkdir "$t/bin"
for tool in grep tr sed sort awk mktemp; do
    printf '#!/bin/sh\nexit 1\n' > "$t/bin/$tool"
    chmod +x "$t/bin/$tool"
    ! PATH="$t/bin:$PATH" "$check" "$t/program" 2> /dev/null || fail "passed with a $tool that fails"
    rm "$t/bin/$tool"
done
# these two are used on the sources first: they fail from the second time on, at the program
for tool in tr sort; do
    # shellcheck disable=SC2016 # the $ of the text are for the script it writes
    printf '#!/bin/sh\n[ ! -e "$0.used" ] || exit 1\n: > "$0.used"\nexec /usr/bin/%s "$@"\n' "$tool" > "$t/bin/$tool"
    chmod +x "$t/bin/$tool"
    ! PATH="$t/bin:$PATH" "$check" "$t/program" 2> "$t/said" || fail "passed with a $tool that fails at the program"
    grep -qF "was not read" "$t/said" || fail "$tool: $(cat "$t/said")"
    rm "$t/bin/$tool"
done
"$check" "$t/program" || fail "refused with nothing broken"

echo "conferir-nomes: ok"
