# Who instantiates for a losing template candidate

Three pairs of programs from a tooling client. In each pair the two files differ only in the
namespace a class and its function live in (`legacy` in `pre`, `acme` in `post`). The exit value
shows whether the signature of a LOSING function template candidate was instantiated.

`bash run.sh <compilers...>` prints the table at C++17 / 20 / 23, -O0 / -O2.

Exit value pre / post (aarch64; clang 22.1.8, clang 19.1.7, g++ 14.2.0; the three standards alike):

| pair | opt | clang 22 | clang 19 | g++ 14 |
|---|---|---|---|---|
| b2 | -O0, -O2 | 7 / 7 | 7 / 50 | 7 / 7 |
| f10b_nontemp | -O0 | 7 / 7 | 7 / 7 | 7 / 7 |
| f10b_nontemp | -O2 | 7 / 7 | 7 / 50 | 7 / 7 |
| f10b_temp | -O0 | 7 / 7 | 7 / 7 | 7 / 7 |
| f10b_temp | -O2 | 7 / 50 | 7 / 50 | 7 / 50 |

With a non-template exact match clang 21 and later do not deduce the template candidates
(spec/sema-overload.md 4.4); [temp.inst]/9 leaves it unspecified.
