# WP-6408: what each program does

`CXX="<compiler> [-fclang-compat=19]" ./run-all.sh` gives one row per program; exit 0 is the right answer. Every column was
run at levels 22 and 19 and both agree in every row ("clang" is clang 22 and clang 19). For main and rounds 2 and 3 the
importer read the module from source and from module files of kinds 1 and 2, with the same rows.

* round 3's base: main at c519b7e8dd; main: 28305c7cb3 (25 December); round 2: the sources of e30071296f; round 3: b0c20f6321.

| program | round 3's base | main | round 2 | round 3 | clang |
|---|---|---|---|---|---|
| F1/a-module-only | ok | ok | ok | ok | ok |
| F1/b-both-queued | ok | ok | **refused** (no `g`) | ok | ok |
| F1/c-both-own-g | ok (11) | ok (11) | **99** | ok (11) | ok (11) |
| F1/d-both-at-once | ok | ok | **refused** (no `g`) | ok | ok |
| F1/e-both-constant | ok | ok | **exit 1** | ok | ok |
| F15/a-key-function | ok | ok | ok | **link:** `K::~K()` | ok |
| F15/b-only-instantiates-a-friend | ok | ok | ok | **link:** `K::~K()` | ok |
| F15/c-friend-template-not-used | ok | ok | ok | ok | ok |
| F15/d-implicit-destructor | ok | ok | ok | **link:** `K::~K()` | ok |
| F15/e-defaulted-assignment | ok | ok | ok | **link:** `K::operator=` | ok |
| F15/f-class-template-base | ok | ok | ok | **link:** `K::~K()` | ok |
| F15/g-key-function-before-the-import | ok | ok | ok | ok | ok |
| F16/a-better-function-later | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| F16/b-class-defined-later | ok (4 4) | ok (4 4) | ok (4 4) | **refused** (`Inc<S>`) | ok (4 4) |
| F16/c-member-function | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| F16/d-static-data-member | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| F16/e-virtual-function | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| F16/f-explicit-specialization | ok (4 4) | ok (4 4) | ok (4 4) | **refused** (specialized late) | ok (4 4) |
| F16/g-function-declared-later | ok (4 4) | ok (4 4) | ok (4 4) | **refused** (no `g`) | ok (4 4) |
| F16/h-no-friend | ok (4 4) | ok (4 4) | ok (4 4) | ok (4 4) | ok (4 4) |
| F18/a-vtable-of-the-importer | ok | ok | ok | ok | ok |
| F18/b-static-in-the-early-drain | **exit 1** | **exit 1** | **exit 1** | ok | ok |
| F18/c-definition-through-an-import | **exit 4** | **exit 4** | **exit 4** | ok | ok |
| F18/d-definition-in-both-texts | **exit 4** | **exit 4** | **exit 4** | ok | ok |
| F18/e-late-vtable | ok | ok | ok | ok | ok |
| F18/f-late-variable | ok | ok | ok | ok | ok |
| F20/a-order-of-instances | ok (0 1 2) | **10 12 1** | ok (0 1 2) | **10 12 1** | ok (0 1 2) |
| F20/b-the-same-without-the-friend | ok (0 1 2) | **10 12 1** | ok (0 1 2) | ok (0 1 2) | ok (0 1 2) |
| F20/c-importer-uses-another-first | ok (1 2) | **2 1** | ok (1 2) | **2 1** | ok (1 2) |
| F20/d-the-same-without-the-friend | ok (1 2) | **2 1** | ok (1 2) | ok (1 2) | ok (1 2) |
| F22/a-using-declaration | **exit 1** | **exit 1** | **exit 1** | **exit 1** | ok |
| X/a-constant-member | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/b-constant-member-no-friend | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/d-constant-variable | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/e-constant-variable-no-friend | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/f-constexpr-function | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/g-constexpr-function-no-friend | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/h-specialization-under-a-seen-template | ok (4 4) | ok (4 4) | ok (4 4) | **refused** (specialized late) | **refused** (specialized late) |
| X/i-function-under-a-seen-template | ok (4 4) | ok (4 4) | ok (4 4) | **5 5** | ok (4 4) |
| X/j-class-under-a-late-template | ok (4 4) | ok (4 4) | ok (4 4) | **refused** (`Inc<S>`) | ok (4 4) |
| X/k-default-member-initializer | module refused | module refused | module refused | module refused | module refused |
| X/m-default-argument | module refused | module refused | module refused | module refused | module refused |
| X/o-explicit-instantiation-in-the-importer | ok | ok | ok | ok | ok |

## F17: instructions of the importer's compile (10^9), N functions `g` in the importer, 50 instantiations

| build | N=200 | 400 | 800 | 1600 |
|---|---|---|---|---|
| release: round 3's base | 0.20 | 0.43 | 1.14 | 3.53 |
| release: main at 056a620cc1 | 0.20 | 0.44 | 1.16 | 3.60 |
| release: round 3 | 0.45 | 1.36 | 4.73 | 17.66 |
| debug: main at 28305c7cb3 | 2.08 | 5.10 | 15.02 | 50.47 |
| debug: round 2 | 2.12 | 5.17 | 15.16 | 50.75 |
| debug: round 3 | 4.67 | 14.71 | 52.05 | 195.73 |

## Notes

* F18/a, e and f hold the right answer in every column. They are written from the review's description; that they fail when
  their condition is removed was not run here.
* F20: the order is unspecified; "ok" there means clang's order.
* X/f and X/g use a `constexpr` function template that the module's unit uses and never defines. Every compiler here
  accepts that; whether the program is valid is in doubt. The argument in PAGE.md does not rest on them.
* X/h is refused by clang as well, so it is no fault of round 3.
