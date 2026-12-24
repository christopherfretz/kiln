#!/usr/bin/env bash
# usage: arm-ceiling.sh WORKTREE XTASK KILN++ [tests...]     ONLY=1: the named tests alone     ALL=1: every test of the list, JOBS (4) at a time, prints only the rows that differ
# ALL=1 is for a stack: a test that came with main changes its count too.
# A test WITHOUT a line in the list is not seen: name it as an argument.
# Counts for target aarch64, on an x86_64 host, the keys-sweep ceilings ([aarch64] in tests/written_refs_census/keys-sweep-per-test.txt)
# that the branch adds or changes. "listed" lower than "arm" = CI's arm lane kiln-22 fails (WP-5987, 2026-12-24: 301 listed, 315 counted here and in CI).
# Library: libstdc++ 14 for arm64 by default. A test that needs <meta> or another GCC 16 header: LIBSTDCXX=16 (headers of the GCC 16.1 tree, x86 c++config;
# only equal or higher counts than CI's are known from it, so a higher number there is no finding by itself).
set -u
. "$(dirname "$(readlink -f "$0")")/env.sh"
H=$KILN_BUILD/arm-headers; R=$H/root/usr/aarch64-linux-gnu/include
if [ ! -d "$R/c++/14" ]; then
  mkdir -p $H/deb $H/root && (cd $H/deb && apt-get download libc6-dev-arm64-cross libstdc++-14-dev-arm64-cross linux-libc-dev-arm64-cross) || exit 2
  for d in "$H"/deb/*.deb; do dpkg-deb -x "$d" $H/root || exit 2; done
fi
[ -d "$R/c++/14" ] || { echo "no arm headers under $R"; exit 2; }
W=$(realpath "$1") X=$(realpath "$2"); ARM_KILN=$(realpath "$3"); shift 3; export ARM_KILN KILN_GCC KILN_REQUIRE_GCC=1
I="-isystem $R/c++/14 -isystem $R/c++/14/aarch64-linux-gnu"; G=$KILN_BUILD/gcc16/usr/local/include/c++/16.1.0
[ "${LIBSTDCXX:-14}" = 16 ] && I="-isystem $G -isystem $G/x86_64-linux-gnu"
C=$(mktemp -d)/k-arm.sh
cat > "$C" <<K
#!/bin/bash
case " \$* " in *stdlib=libc++*) X="";; *) X="$I";; esac
KILN_LLVM_DIR=$KILN_BUILD/llvm22cxx19 exec \$ARM_KILN --target=aarch64-linux-gnu \$X "\$@" -idirafter $R
K
chmod +x "$C"; cd "$W" || exit 2; F=tests/written_refs_census/keys-sweep-per-test.txt; echo "== $(git rev-parse --short HEAD)"
one() {
  local T=$1 o l a
  o=$(ulimit -v 16777216; timeout 1500 nice -n 10 "$X" test -j 1 --compiler "$C" --written-ref-keys-sweep "$T" 2>&1)
  l=$(grep "^$T " $F | cut -d' ' -f2-); a=$(echo "$o" | grep -oE 'place-incomplete:.*written-rows' | head -1 | sed 's/place-incomplete: *//; s/ written-rows//')
  if [ -n "${ALL:-}" ] && [ -n "$a" ] && [ "$(echo $l | tr ' ' '\n' | sort | tr '\n' ' ')" = "$(echo $a | sed 's/\([^ ]\) \([0-9]\)/\1=\2/g' | tr ' ' '\n' | sort | tr '\n' ' ')" ]; then echo "SAME $T"; return; fi
  echo "$(basename "$T") | listed $l | arm $a $(echo "$o" | grep -E 'fatal error|error:|^test result' | head -1 | cut -c1-160)"
}
export -f one; export X C F ALL
if [ -n "${ALL:-}" ]; then L=$(sed -n 's/^\(tests[^ ]*\) .*/\1/p' $F); elif [ -n "${ONLY:-}" ]; then L=; else L=$(git diff "$(git merge-base origin/main HEAD)" HEAD -- $F | sed -n 's/^+\(tests[^ ]*\) .*/\1/p'); fi
printf '%s\n' $L "$@" | sed '/^$/d' | xargs -r -P "${JOBS:-4}" -I{} bash -c 'one {}' | awk '/^SAME /{n++; next} {print; d++} END{print "== same " n+0 ", rows above " d+0}'
