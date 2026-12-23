#!/bin/bash
# ir.sh <base kiln++> <head kiln++> [worktree] : IR (-O0) and diagnostics of every test that contains an
# expansion statement, base against head, x86_64 and aarch64, at -fclang-compat=22 and 19. Exit 1 on a difference.
B=$(realpath "$1"); H=$(realpath "$2"); W=${3:-$B/worktrees/wp-5619}; O=$(mktemp -d); bad=0
PAT=${PAT:-template for}   # e.g. PAT='operator(<=>|==).*default' for the defaulted comparisons
files=$(grep -rlE "$PAT" "$W/tests/conformance" "$W/tests/codegen" "$W/tests/stress" --include=*.cpp | sort)
one() { # file target level
  f=$1; a="$(sed -n 's,^//@ args: ,,p' "$f" | tr '\n' ' ' | sed 's,%{gcc_toolchain},$B/gcc16/usr/local,g')"
  std=$(sed -n 's,^//@ std: ,,p' "$f" | awk '{print $1; exit}'); k=$(echo "$f" | md5sum | cut -c1-12)
  cd "$(dirname "$f")"
  for v in "b $B" "h $H"; do set -- $v; timeout 170 "$2" -std=${std:-c++26} --target=$T $a -fclang-compat=$L -O0 -S -emit-llvm -o "$O/$k.$1.ll" "$f" >"$O/$k.$1.diag" 2>&1; echo "rc=$?" >>"$O/$k.$1.diag"; done
  cmp -s "$O/$k.b.diag" "$O/$k.h.diag" || echo "DIAG $f"
  if [ -s "$O/$k.b.ll" ] || [ -s "$O/$k.h.ll" ]; then echo HAVE; cmp -s "$O/$k.b.ll" "$O/$k.h.ll" || echo "IR $f"; fi
}
export -f one; export B H O
for T in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do for L in 22 19; do export T L
  r=$(echo "$files" | xargs -P 6 -I{} bash -c 'one {}')
  echo "$T level=$L files=$(echo "$files" | wc -l) with-IR=$(echo "$r" | grep -c '^HAVE') ir-differ=$(echo "$r" | grep -c '^IR') diag-differ=$(echo "$r" | grep -c '^DIAG')"
  echo "$r" | grep -v '^HAVE' | grep . && bad=1; find "$O" -mindepth 1 -delete
done; done; rmdir "$O"; exit $bad
