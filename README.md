# WP-5855 step 1 programs (main 074b58d6, C++17)

An alias with dependent arguments, and a better overload for argument-dependent lookup declared between two uses of it.

| program | level | keys alone | keys + dump | clang (same level) |
|---|---|---|---|---|
| e1.cpp | 19 | accepted | `redefinition of 'f2'` | `redefinition of 'f2'` |
| e1.cpp | 22 | `redefinition of 'f2'` | `redefinition of 'f2'` | `redefinition of 'f2'` |
| e2.cpp, symbol of `f2<int>` | 19 | `_Z2f2IiEiP1XIT_cE` | `_Z2f2IiEiP1XIT_iE` | `_Z2f2IiEiP1XIT_iE` |
| e2.cpp, symbol of `f2<int>` | 22 | `_Z2f2IiEiP1XIT_iE` | `_Z2f2IiEiP1XIT_iE` | `_Z2f2IiEiP1XIT_iE` |
| e2.cpp, key `alias:A<type-parameter-0-0, 0>` | 19 | `unaccounted=0 cert=1`, one `made=` row | `unaccounted=1 diverged cert=0`, two rows | |
| the same key | 22 | `unaccounted=1 diverged cert=0` | the same | |

"Keys alone" for the key: the file is written as a PCH with `-fkiln-written-refs -fkiln-written-ref-keys`, then an empty unit loads it with the dump.

n1.cpp: the same with arguments that are not dependent. kiln prints exit code 11 at both levels, as g++ 14; clang 19 and 22 give 14. This is the documented rule (WP-3587, spec/sema-templates.md 4.10). Its key is `cert=1` with both places.
