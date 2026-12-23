cd $B/wp-5656-probes/r
for f in ${F:-*.cpp}; do for k in ${KS:-$B/bin/main-301d44dbb/kiln++ ../bin-exp1/kiln++ clang++-22 clang++-19 $B/gcc16/usr/local/bin/g++}; do printf '%s %s: ' $f $k; $k -std=c++20 -w $f -o x.out >x.txt 2>&1 && { LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64 ./x.out; echo "rc $?"; } || grep -m1 -E 'error|undefined' x.txt; done; done
