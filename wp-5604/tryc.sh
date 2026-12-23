IFS=$'\t' read -r n a <<< "$1"; clang++-22 $a >/dev/null 2>&1 && $B/bin/main-15068a2d8/kiln++ $a >/dev/null 2>&1 && echo "$1"
