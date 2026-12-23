# Throwaway switches

`x2-toggles.patch` applies to main 15068a2d8. It is measuring code, not for merging. The compiler then reads the environment variable `KILN_X`, a sum of bits. With `KILN_X` unset the work done is main's.

| bit | effect | used for |
|---|---|---|
| 1 | the macro scan covers only `#include` / `#embed` | WP-5627 (package A) |
| 2048 | derived-from test answers at once when the class is complete | WP-5628 (package B) |

The other bits skip further record work: 2 end-of-scope bookkeeping, 4 nearest recorded place, 8 carry for rebuilt qualifiers, 16 statement ends, 32 partial argument ranges, 64 declaration-type spans, 256 written alias types, 1024 scopes around written expressions. Bit 128 answers the inclusion check with false; bit 4096 had no effect of its own. `KILN_XC=<table name>` ignores inserts into one table.

The output check for bits 1 and 2048 covered 9,368 conformance files. It did not cover the `written_refs` and module tests.
