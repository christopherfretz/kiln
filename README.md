# WP-5683: cost of the second evaluation of static class objects, and of the operation after each constructed class array

Base 02c0bcdcf (WP-5584), head 32e95497b (WP-5683), release builds, level 22, x86_64. User instructions (`perf stat -e instructions:u`), least of 5 runs.

## Programs aimed at the two places

`kiln++ -w -std=c++20 -fconstexpr-steps=100000000 -fsyntax-only <file>`, and the same with `-S -o /dev/null`. The programs with variables have 3000 of them, the array programs construct 400,000 arrays.

| file `static-second-...` | what | `-fsyntax-only`, million | head | `-S`, million | head |
|---|---|---|---|---|---|
| arrays | `P p[1]` in a loop | 1322.4 | +3.45 % | 1346.6 | +3.39 % |
| arrays8 | `P p[8]` in a loop | 4697.2 | +0.97 % | 4721.4 | +0.97 % |
| const | `L c(sq(20) + i);` | 463.8 | -0.06 % | 746.1 | -0.04 % |
| dyn | `L y(ext() + i);` | 428.7 | +2.81 % | 2092.7 | +0.77 % |
| dynlate | `L z(sq(200) + ext() + i);` | 569.1 | +94.82 % | 2625.7 | +20.51 % |
| nonconst | `L w(1, i);` | 251.3 | +4.60 % | 1731.1 | +0.66 % |
| ref | `const int &r = ext() + i;` | 267.1 | +14.22 % | 1808.5 | +2.12 % |
| scalar | `int k = sq(200) + ext() + i;` | 938.5 | +0.40 % | 2722.5 | +0.30 % |

The first evaluation takes `sq` from the call memo. The second is a lax fold, and lax calls are not memoized (spec/oven.md), so it runs the loop again for each object.

Thousand instructions per variable, 500 variables `sq(N) + ext() + i`, `-fsyntax-only`:

| N | class object, base | class object, head | scalar, base | scalar, head |
|---|---|---|---|---|
| 20 | 203 | 226 | 173 | 174 |
| 200 | 203 | 383 | 330 | 332 |
| 2000 | 207 | 1958 | 1905 | 1906 |

A scalar pays for the second evaluation in the base too.

## bench/oven

`kiln++ -std=c++26 -fsyntax-only <the program's own //@ args> bench/oven/<file>`

| program | base, million | head | base MiB | head MiB |
|---|---|---|---|---|
| builtins-memcpy.cpp | 60.8 | +0.00 % | 22 | 22 |
| builtins-popcount.cpp | 1444.9 | +0.00 % | 22 | 22 |
| builtins-strlen.cpp | 89.9 | +0.00 % | 22 | 23 |
| churn-list.cpp | 412.1 | +0.00 % | 22 | 23 |
| churn-mixed.cpp | 84.3 | +0.00 % | 22 | 22 |
| churn-string.cpp | 11431.2 | +0.00 % | 22 | 24 |
| churn-tree.cpp | 499.9 | +0.00 % | 23 | 24 |
| churn-vector.cpp | 14483.5 | +0.00 % | 22 | 23 |
| class-churn.cpp | 3457.0 | +0.00 % | 24 | 26 |
| fib.cpp | 7.9 | +0.00 % | 21 | 22 |
| inplace-alloc.cpp | 2381.0 | +0.00 % | 36 | 36 |
| inplace-union.cpp | 2529.0 | +0.00 % | 36 | 36 |
| sieve-nohdr.cpp | 170.8 | +0.00 % | 22 | 22 |
| sieve.cpp | 915.1 | -0.01 % | 33 | 34 |
| soa.cpp | 1310.5 | +0.00 % | 23 | 23 |
| sort-nohdr.cpp | 443.8 | +0.00 % | 22 | 22 |
| sort.cpp | 2252.4 | +0.00 % | 41 | 42 |
| string-view-find-if.cpp | 9715.6 | +0.00 % | 42 | 43 |
| string-view-pairs.cpp | 9508.2 | -0.00 % | 40 | 41 |
| string.cpp | 2343.3 | +0.02 % | 39 | 40 |
| switch-dense.cpp | 5466.6 | -0.00 % | 22 | 22 |
| table-nohdr.cpp | 956.3 | +0.00 % | 23 | 23 |
| table.cpp | 1578.2 | -0.01 % | 36 | 36 |
| time-trace.cpp | 4883.1 | +0.00 % | 22 | 23 |
| trial-rollback.cpp | 800.5 | +0.01 % | 22 | 22 |
| vector-alloc.cpp | 7750.2 | +0.01 % | 50 | 50 |
| virtual-dispatch.cpp | 283.4 | +0.00 % | 23 | 23 |
| wide-struct-read.cpp | 7327.9 | -0.00 % | 40 | 40 |
| wide-struct-store.cpp | 1902.4 | +0.00 % | 44 | 44 |
