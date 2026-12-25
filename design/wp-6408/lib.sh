# lib.sh: sourced by each run.sh. CXX: the compiler with its flags. ROUTE=src|1|2: how an importer reads a
# module (src: its source, kiln only; 1, 2: a module file of that kind; for clang always a module file).
# A program is a folder: main.cpp, `modules` (the module units in order, one name per line), optional
# further *.cpp. A right answer is exit 0. One line per program: finding/program and what happened.
ROUTE=${ROUTE:-src}
case "$($CXX --version | head -1)" in kiln*) KILN=1;; *) KILN=;; esac
one() {
  src=$1; w=$(mktemp -d); cp "$src"/* "$w"; r=$(cd "$w" && build); rm -f -- "$w"/* ; rmdir "$w"
  printf '%-34s %s\n' "$(basename "$(dirname "$src")")/$(basename "$src")" "$r"
}
err() { grep -m1 -E 'error|undefined reference' e.txt | sed -E "s/.*(error: |undefined reference)/\1/; s/^error: //" | cut -c1-70; }
build() {
  fm=; objs=; std="-std=c++20 -w"
  for m in $(cat modules 2>/dev/null); do
    if [ -n "$KILN" ] && [ "$ROUTE" = src ]; then f=$m.cppm
    else k=; [ -n "$KILN" ] && k=-fkiln-bmi-kind=$ROUTE
      $CXX $std $k $fm --precompile $m.cppm -o $m.pcm 2> e.txt || { echo "module $m refused: $(err)"; return; }; f=$m.pcm; fi
    if [ -n "$KILN" ]; then $CXX $std $fm -c -x c++-module $m.cppm -o $m.o 2> e.txt; else $CXX $std $fm -c $m.pcm -o $m.o 2> e.txt; fi || { echo "module $m refused: $(err)"; return; }
    fm="$fm -fmodule-file=$m=$f"; objs="$objs $m.o"
  done
  for c in *.cpp; do
    $CXX $std $fm -c $c -o ${c%.cpp}.o 2> e.txt || { echo "refused: $(err)"; return; }
    [ $c = main.cpp ] || objs="$objs ${c%.cpp}.o"
  done
  $CXX main.o $objs -o prog 2> e.txt || { echo "link: $(err)"; return; }
  out=$(./prog); rc=$?; [ $rc = 0 ] && s=ok || s=WRONG; echo "$s exit $rc${out:+ prints $out}"
}
