# ircmp.sh <new kiln++> <file list> <out>: records off, IR and diagnostics, baseline against new
N=$1; L=$2; O=$3
one() { f=$1; N=$2; B=$B/bin/main-15068a2d8/kiln++
 std=$(grep -m1 -oE '^//@ std: *\S+' $f | awk '{print $3}'); std=${std:-c++20}
 args=$(grep -E '^//@ args:' $f | sed 's/^\/\/@ args: *//' | tr '\n' ' ' | sed -E 's/-fkiln-(written|dump)[a-z-]*//g; s/%\{?[a-z_]*\}?//g')
 for lv in 22 19; do for a in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  r=()
  for k in $B $N; do r+=("$( (ulimit -v 8388608; cd $(dirname $f); timeout 900 $k --target=$a -std=$std -fclang-compat=$lv $args -S -emit-llvm -o - $(basename $f) 2>&1; echo "rc=$?") | sed -E "s,$B/worktrees/(main-base|wp-5613|[a-z0-9-]*)/resource,RES,g" | md5sum)"); done
  [ "${r[0]}" = "${r[1]}" ] && echo "same $lv $a $f" || echo "DIFF $lv $a $f"
 done; done; }
export -f one
xargs -P 3 -I{} bash -c 'one {} '$N < $L > $O; cut -d' ' -f1 $O | sort | uniq -c
