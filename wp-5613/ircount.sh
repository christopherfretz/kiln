one() { f=$1; std=$(grep -m1 -oE '^//@ std: *\S+' $f | awk '{print $3}'); std=${std:-c++20}
 args=$(grep -E '^//@ args:' $f | sed 's/^\/\/@ args: *//' | tr '\n' ' ' | sed -E 's/-fkiln-(written|dump)[a-z-]*//g; s/%\{?[a-z_]*\}?//g')
 cd $(dirname $f); timeout 60 $B/bin/main-15068a2d8/kiln++ --target=x86_64-unknown-linux-gnu -std=$std -fclang-compat=22 $args -S -emit-llvm -o /dev/null $(basename $f) >/dev/null 2>&1; echo $?; }
export -f one; xargs -P 4 -I{} bash -c 'one {}' < irlist | sort | uniq -c
