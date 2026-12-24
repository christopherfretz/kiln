# WP-6070: a module image instantiates an initializer that nobody needs

A specialization that is named only in an unevaluated operand of a module
(`sizeof(bv<short *>)`) gets its initializer instantiated by the importer when
the import goes through the declaration image. If the initializer is not valid
for the type, the valid program is rejected.

| pair | what names the specialization | image | replay | clang 22 / 19 |
|---|---|---|---|---|
| `v` | variable template in the `sizeof` of a constexpr variable | rejected | accepted | accepted |
| `s` | static data member of a class template, same place | rejected | accepted | accepted |
| `f` | variable template in the `sizeof` of an inline function | rejected | accepted | accepted |
| `start` | inline variable template with start-up code, in `sizeof` | accepted, nothing starts | the same | the same |

Main 69eb598d4 and e72057bf5, levels 22 and 19, x86_64 Linux, 2026-12-24.

## Commands

    kiln++ -std=c++20 -fkiln-bmi-image --precompile v.cppm -o v.pcm
    kiln++ -std=c++20 -fkiln-bmi-image -fmodule-file=m=v.pcm -O0 -S -emit-llvm v.cpp -o v.ll

The same with `-fno-kiln-bmi-image` in both for replay, and with
`-fclang-compat=19` in both for level 19.

Error: `type 'short *' cannot be used prior to '::' because it has no members`.

## Where (by reading, not proved by a change)

`image_mark_specs` (crates/kiln_sema/src/bmi_image/spec.rs) calls
`note_var_rereferenced` for every specialization with the REFERENCED flag. The
flag does not say whether the name stood in an unevaluated operand. A cure must
keep the initializers that are needed: those of variables named in evaluated
operands of the module.
