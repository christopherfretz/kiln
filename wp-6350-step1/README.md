# WP-6350, step 1: a class that another compiler completes and kiln does not

**Subject.** A constraint uses a class template specialization that nobody has completed, in an expression whose value does not need it. Some compilers complete the class there; kiln does not, and its key says nothing about it. If the class declares a friend, another part of the program can then have a different value in that compiler although kiln gives the key `cert=1`: a false certificate.

**Decision.** No change now. These are constructed forms, none occurs in the standard headers, and kiln gives clang's answer for groups 1 and 2 below. A row that names the class would be a false record, since kiln does not complete it. If a count is ever not zero, such a key loses its certificate with a counted miss.

## Files

- `forms.txt`: 48 forms of using the class, each with the answer of every compiler (the count of 47 given before was one short)
- `certificates.txt`: the programs of the question and their controls, with the answers and kiln's certificate
- `programs/forms/`, `programs/table/`: the programs of the two tables
- `programs/no-use/`: seven of them without the use, for comparison
- `counter.patch`: the counter, a patch against main 928f67c04806; measuring only, not meant to land

Each program is compiled without and with `-DB`, which adds a friend to the class, and returns 7 or 50. `-std=c++20`, one program per compiler run. Compilers: g++ 13.3, 14.2, 16.1; clang 19, 22; kiln at levels 22 and 19 (a build of main 1e6936393e4d).

## The forms kiln does not complete the class for

1. **g++ 13 only** (8 forms): a discarded expression of the class type, such as `(void)u`, the left operand of a comma, or `u`, `*p`, `{ u }` as a requirement.
2. **All three g++** (2 forms): `u.*pm`, `p->*pm`.
3. **All five other compilers** (5 forms): `static_cast` to a reference to the same class. This is a wrong value in kiln and a package of its own, WP-6353.

## The count

A key counts if it is certified, its constraint has one of these forms on a class that the unit never completes, and no row names the class. Also counted: a certified key over a concept or constraint that has no key of its own (`D` in `n_*`).

**Standard headers, all of them in one unit, C++23: 0 everywhere.**

| headers | certified keys at 22 | counted | certified keys at 19 | counted |
|---|---|---|---|---|
| libstdc++ 13 | 6,561 | 0 | 7,477 | 0 |
| libstdc++ 14 | 7,063 | 0 | 7,805 | 0 |
| libc++ 22 | 3,115 | 0 | 4,059 | 0 |

**Control.** With programs `a` and `n_c` appended to the libstdc++ 13 unit, at level 22, the counter reports exactly these two: 2 of 6,563.

**Conformance tests, level 22:** **running**: 34 of 607 batches are through (616 source files, 12,342 certified keys): 0 counted. The final number follows.

## Limits of the counter

- The second kind of key is found only over a concept or constraint without a key, not over an alias or a default argument without one.
- A use in a constraint that is not dependent is counted although the class is completed at the constraint's definition (`nd_b`): it can count too many, not too few.
- It sees the forms of the list above. A form that is not in `forms.txt` was not tried.
- The headers were counted on x86_64 only.

## Use

Apply the patch, build `kiln_driver`, then run with `KILN_CNT6350=1` in the environment:

```
kiln --driver-mode=g++ -std=c++23 -fsyntax-only -fkiln-written-ref-keys <file>
```

- `cnt6350-total`: how many expressions, keys and certified keys the unit has
- `cnt6350 key=...`: a key with such a use. It counts if `cert=1`, `late=0` (never completed later), `cov=0` (no row names the class) and `comp=1` (the class has a definition)
- `cnt6350-over key=...`: a certified key over a use that has no key of its own
- `cnt6348 key=...`: another question, WP-6348 (a member of an enclosing class template in a skipped argument); its counts follow
