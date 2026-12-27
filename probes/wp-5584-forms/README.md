# Programs in which WP-5584 alone is worse than main (not for merging)

An `inline` variable, or a variable template, is shared by an executable and a
shared library. kiln compiled one of the two, clang the other. Main gives the
right value; WP-5584 without WP-5804 gives 0 or ends with SIGSEGV.

**There are 19 forms.** An earlier list named ten: 01 to 09 and 12. The forms
10, 11 and 13 to 19 are missing from it.

- **01 to 11:** the initializer reads `v`, which is declared before the variable
  and defined after it (in 10 and 11 it is the other member that reads `v`).
- **12 to 19 do not depend on a late definition.** The initializer calls
  `constexpr const int &at(double x) { return a[x / 0.0 > 0]; }`: it folds, but
  a division by zero is not a constant expression. `v` stands in these headers
  and is not used.

## Contents

- `programs/<number>-<name>-<place>/`: `h.h` and the units. `file` = the variable
  is at file scope, `ns` = in a namespace. 07, 08 and 09 are wrong in a
  namespace only.
- `results.tsv`: the recorded cells of these forms, one per line, also for variable
  templates. Their programs are not here: `template <class T>` stands for `inline`, the
  units read `m<int>`, and `inline int q() { return <read> + 1; }` follows the variable
  before `v` is defined.
- `run.sh <kiln++> <22|19> [directory ...]`: builds and runs both roles at -O0 and
  -O2. New, written from the commands below; tried with stand-in compilers only.
- `deviations-row-draft.txt`: a draft of the row, new as well.

## How it was run

x86-64 Linux, clang 22 and 19. `<exe>` and `<lib>` are the two compilers, for kiln
with `-fclang-compat=<level>`; clang of the same level links. 02 to 19:

    clang++-22 -c main.cpp
    <exe> -std=c++20 -w <-O0|-O2> -fPIC -c one.cpp -o one.o
    <lib> -std=c++20 -w <-O0|-O2> -fPIC -c two.cpp -o two.o
    clang++-22 -shared two.o -o libt.so
    clang++-22 main.o one.o ./libt.so -Wl,-rpath,<directory> -o x && ./x

The right output is `5 5`: the executable's read, then the library's. 01, where the
start of each unit reads the variable:

    <lib> -std=c++20 -w -O0 -fPIC -c lib.cpp -o lib.o
    clang++-22 -shared lib.o -o libzz.so
    <exe> -std=c++20 -w -O0 -c main.cpp -o main.o
    clang++-22 main.o -L. -lzz -Wl,-rpath,. -o a.exe && ./a.exe

The right output is `exe 55 lib 55`.

In the runs of 02 to 19 the header's text stood in each unit; here it is included.
That is the only difference to the programs that ran.

**Compilers.** WP-5584: a debug build of 346e60a0a9a1 (02 to 19), a debug build of its
third round (01). Main: c519b7e8dd (02 to 19), 69eb598d4 (01). The forms 02 and 05 to 09
gave the same with a release build of the landing tree, the content of 6f3e99aa31fd as
its author named it. No form ran on a merge with a later main.

## Results

The last four columns give the output. Where no -O is named, -O0 and -O2 agree. `P` is
`struct P { int n; constexpr P(int x) : n(x) {} };`.

| | declaration | wrong at | levels run | template too | WP-5584: executable by kiln, library by clang | WP-5584: the reverse | main: executable by kiln | main: the reverse |
|---|---|---|---|---|---|---|---|---|
| 01 | `inline const int m = v + 1; static int q = m + 0;` | file scope (the only place run) | 22 and 19 | not run | SIGSEGV while loading, -O0 | see below | `exe 55 lib 55` | `exe 55 lib 55` |
| 02 | `inline const std::initializer_list<int> m = {v + 1, 2, 3};` | file scope and namespace | 22 | no | `0 0` | SIGSEGV | SIGSEGV at -O0, `5 5` at -O2 | `5 5` |
| 03 | `inline std::initializer_list<int> m = {v + 1, 2, 3};` | file scope and namespace | 22 | no | `0 0` | SIGSEGV | `5 5` | `5 5` |
| 04 | `typedef const int T2[2]; inline T2 &m = {v + 1, 2};` | file scope and namespace | 22 | yes | `0 0` | SIGSEGV | `5 5` | `5 5` |
| 05 | `inline int &&m = v + 1;` | file scope and namespace | 22 | yes | `0 0` | `5 5` | `5 5` | `5 5` |
| 06 | `struct A { const int &r; }; inline A m = {v + 1};` | file scope and namespace | 22 | no | `0 0` | `5 5` | `5 5` | `5 5` |
| 07 | `inline const P &m = P(v + 1);` | namespace | 22 | no | `0 0` | `5 5` | `5 5` | `5 5` |
| 08 | `inline const int &m = P(v + 1).n;` | namespace | 22 | no | `0 0` | `5 5` | `5 5` | `5 5` |
| 09 | `inline const P &m = {v + 1};` | namespace | 22 | no | `0 0` | SIGSEGV | `5 5` | `5 5` |
| 10 | `struct A { const int &r; int s; }; inline A m = {5, v + 1};` | file scope and namespace | 22 and 19 | no | `0 0` | `5 5` | `5 5` | `5 5` |
| 11 | `struct A { const int &r; const int &s; }; inline A m = {5, v + 1};` | file scope and namespace | 22 and 19 | no | `0 0` | `5 5` | `5 5` | `5 5` |
| 12 | `inline const int &m = at(1) + 1;` | file scope and namespace | 22 and 19 | yes | `0 0` | `5 5` | `5 5` | `5 5` |
| 13 | `inline const double &m = at(1) + 1;` | file scope and namespace | 22 and 19 | yes | `0 0` | SIGSEGV | `5 5` | `5 5` |
| 14 | `struct A { const int &r; }; inline A m = {at(1) + 1};` | file scope and namespace | 22 and 19 | yes | `0 0` | `5 5` | `5 5` | `5 5` |
| 15 | `struct A { const int &r; }; inline const A m = {at(1) + 1};` | file scope and namespace | 22 and 19 | yes | `0 0` | `5 5` | SIGSEGV at -O0, `5 5` at -O2 | `5 5` |
| 16 | `inline int &&m = at(1) + 1;` | file scope and namespace | 22 and 19 | yes | `0 0` | `5 5` | SIGSEGV at -O0, `5 5` at -O2 | `5 5` |
| 17 | `inline const P &m = P(at(1) + 1);` | file scope and namespace | 22 and 19 | yes | `0 0` | `5 5` | SIGSEGV at -O0, `5 5` at -O2 | `5 5` |
| 18 | `typedef const int T2[2]; inline T2 &m = {at(1) + 1, 2};` | file scope and namespace | 22 and 19 | yes | `0 0` | SIGSEGV | SIGSEGV at -O0, `5 5` at -O2 | `5 5` |
| 19 | `struct A { const int &r; }; inline const A &m = {at(1) + 1};` | file scope and namespace | 22 and 19 | yes | SIGSEGV | SIGSEGV | SIGSEGV at -O0, `5 5` at -O2 | `5 5` |
- **Levels:** 02 to 09 ran at 22 only with these two builds, 10 to 19 at 22 and 19 with
  the same answers.
- **"Template too":** the same declaration as a variable template is wrong in the same
  way. 01 was not run as one.
- **Right with WP-5584 in 02 to 19:** both objects in one static link, in both orders,
  and kiln on both sides of the shared library.
- **01, the rest:** with the library by clang at -O2, and in the reverse, it ran only with
  a merge of WP-5584 and WP-5804's first state. Library by clang at -O2: no crash,
  `exe 55 lib 5`, as with main. The reverse: `exe 55 lib 5` at -O0, where main gives
  `exe 55 lib 55`; `exe 05 lib 55` at -O2, as with main. clang on both sides gives
  `exe 55 lib 55` at -O0 and `exe 05 lib 5` at -O2.
- **Why:** clang emits the value of these variables, or of the temporaries they refer to,
  as data and reads it without a start. WP-5584 emits 0 and a start, so the side that
  relies on data reads 0, and a start can write to the other side's read-only data. In 01
  it is the other way round: kiln has the data and clang the start.

**For a test:** the table is for x86-64. No aarch64 run is recorded.
