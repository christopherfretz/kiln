#!/usr/bin/env bash
# stale-files.sh <writer kiln++> <reader kiln++> <m.cppm> <use.cpp> [flags for both, e.g. -std=c++20 -fclang-compat=22 -fkiln-written-ref-keys] -- [flags of the read only, e.g. -fkiln-dump-written-refs -fsyntax-only]
# The gate of 2026-12-23 (until WP-5749 lands): a file written by main and read by your head, both started as the SAME path.
# m.cppm starts with `export module m;`, exports with `export ` prefixes at line starts; use.cpp has no import/include.
# Prints, for PCH / replayed module / declaration image: what the reader did with the file (-v lines), its exit code,
# and the diff of its output against the same three files written by the READER itself (empty = no difference).
set -u
W=$(realpath "$1"); R=$(realpath "$2"); M=$(realpath "$3"); U=$(realpath "$4"); shift 4
B=(); while [ $# -gt 0 ] && [ "$1" != "--" ]; do B+=("$1"); shift; done; [ $# -gt 0 ] && shift; D=("$@")
# A package that changes VALUES: the gate is a constant AIMED at its change (WP-5674: the general program passed, the aimed one found a wrong length). A general program is no evidence.
# 2026-12-23 13:05: the module case must import a CONSTANT, not only call a function.
grep -qE '^export .*constexpr' "$M" || echo "WARNING: m.cppm exports no constexpr variable; add one that depends on what your package changes"
grep -qE '\[[^]]*[a-zA-Z_][^]]*\]|static_assert' "$U" || echo "WARNING: use.cpp uses no constant as an array bound or in a static_assert"
T=$(mktemp -d); mkdir "$T/b" "$T/w" "$T/r"; cd "$T"
as() { cp -f "$1" b/kiln++.n && mv -f b/kiln++.n b/kiln++; shift; ./b/kiln++ "$@"; }
sed 's/^export module m;//; s/^export //' "$M" > h.h; cp "$M" m.cppm; { echo 'import m;'; cat "$U"; } > imp.cpp; cp "$U" use.cpp
for k in w r; do [ $k = w ] && C=$W || C=$R
  # the same file names for both writers: only the bytes differ
  as "$C" "${B[@]}" -x c++-header h.h -o p.pch || echo "$k: PCH not written"
  as "$C" "${B[@]}" --precompile m.cppm -o m.pcm || echo "$k: module not written"
  as "$C" "${B[@]}" -fkiln-bmi-image --precompile m.cppm -o i.pcm || echo "$k: image not written"
  as "$R" "${B[@]}" "${D[@]}" -v -include-pch p.pch use.cpp > $k/pch 2>&1; echo "exit $?" >> $k/pch
  as "$R" "${B[@]}" "${D[@]}" -v -fmodule-file=m=m.pcm imp.cpp > $k/module 2>&1; echo "exit $?" >> $k/module
  as "$R" "${B[@]}" "${D[@]}" -v -fkiln-bmi-image -fmodule-file=m=i.pcm imp.cpp > $k/image 2>&1; echo "exit $?" >> $k/image
  rm -f p.pch m.pcm i.pcm
done
for f in pch module image; do echo "== $f"; for k in w r; do echo "$k: $(grep -iE 'snapshot|declaration image|replay|parsed module|imported' $k/$f | grep -v '^ *"' | cut -c1-200 | head -3 | tr '\n' ';') $(tail -1 $k/$f)"; done
  diff w/$f r/$f | grep -viE 'snapshot|declaration image' | grep '^[<>]' | head -40; done
echo "files: $T"
