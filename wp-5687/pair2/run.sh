K=${K:-$B/bin/main-301d44dbb/kiln++}
for v in $*; do for n in legacy acme; do for s in 11 20; do o="$v.$n c++$s:"
 for c in "k22|$K -fclang-compat=22" "k19|$K -fclang-compat=19" "k22facts|$K -fclang-compat=22 -fkiln-static-init-facts" "c22|clang++-22" "c19|clang++-19" "g14|g++" "g16|env LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64 $B/gcc16/usr/local/bin/g++"; do
 rm -f x.out; ${c#*|} -w -std=c++$s $v.$n.cpp -o x.out >x.err 2>&1; r=$?; if [ $r = 0 ]; then LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64 ./x.out; r=$?; else r="cc$r"; fi; o="$o ${c%%|*}=$r"; done; echo "$o"; done; done; done
