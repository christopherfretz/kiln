#!/bin/bash
# format-check.sh [worktree...]: before the long gates. Does a branch add something stored (diagnostic id, field or variant of a
# Snap type's file, dump field, image field) without a new version? Takes seconds; it lists candidates, a person decides.
# Default: the current directory.
[ $# -gt 0 ] || set -- "$PWD"
for w in "$@"; do
  [ -e "$w/.git" ] || continue
  b=$(git -C "$w" merge-base HEAD origin/main 2>/dev/null) || continue
  d(){ git -C "$w" diff "$b" -- "$@"; }
  ids=$(d crates/kiln_diag/src/ids | grep -c '^+[a-z_0-9]* = ')
  pch=$(d crates/kiln_driver/pch-snapshot-format.txt | grep -c '^+[0-9]')
  img=$(d crates/kiln_sema/src/bmi_image.rs | grep -c '^+.*IMAGE_VERSION: u32')
  fld=0; names=
  for f in $(git -C "$w" diff --name-only "$b" -- 'crates/*/src/*.rs'); do
    git -C "$w" show "HEAD:$f" 2>/dev/null | grep -q 'derive(.*Snap' || continue
    n=$(d "$f" | grep -cE '^\+ +(pub(\([a-z]+\))? )?[a-z_0-9]+: [A-Za-z(&\[].*,$|^\+ +[A-Z][A-Za-z0-9]*(\(.*\))?,$')
    [ "$n" -gt 0 ] && { fld=$((fld+n)); names="$names ${f#crates/}:$n"; }
  done
  [ "$ids" -gt 0 ] || [ "$fld" -gt 0 ] || continue
  v=ok; [ "$ids" -gt 0 ] && [ "$pch" = 0 ] && v="MISSING PCH LINE"
  [ "$v" = ok ] && [ "$fld" -gt 0 ] && [ "$pch" = 0 ] && v="look (fields/variants in files with Snap types)"
  echo "$(basename "$w") $(git -C "$w" rev-parse --short=12 HEAD): new ids $ids, pch lines $pch, image bump $img, candidates $fld -> $v$names"
done
