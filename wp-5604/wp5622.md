# WP-5622: a large array of `literal + enumerator` costs 23 times a large array of literals

Generators (300,000 elements each):

    python3 -c "print('enum{K=3};unsigned t[300000]={'+','.join('%d+K'%i for i in range(300000))+'};')" > sum.cpp
    python3 -c "print('unsigned t[300000]={'+','.join('%d'%i for i in range(300000))+'};')" > lit.cpp

Flags: `kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -w -fsyntax-only <file>`
Compiler: kiln++ release build of main 15068a2d8, x86_64 host.
Measured: `perf stat -e instructions:u`, three runs each (user-space instructions of the whole process, not wall time).

| file | run 1 | run 2 | run 3 |
|---|---|---|---|
| sum.cpp | 140,506,807,065 | 140,506,806,422 | 140,506,814,129 |
| lit.cpp | 6,169,685,467 | 6,169,649,100 | 6,169,651,493 |

The cause was not investigated.
