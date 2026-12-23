# An old module file gives an importer other start-up code (WP-5687, for WP-5749)

`m.cppm` holds two inline variables, `w` and `u`. Exactly one of them needs code at start-up. Which one depends on
`read`, and `read` depends on whether `d` is constant at its declaration, where the function `late` is not defined yet.
WP-5584 changed that answer at level 22.

`run.sh` compares two module files of the same source: one written by the reader itself ("own"), one by an older kiln
("old"). It looks at the emitted IR only: the bound of `b` (the value of `read`), the names in `@llvm.global_ctors`, and
the initial values of `u` and `w`. No option or environment variable of WP-5687 is used.

## Run

```
bash run.sh <reader kiln++> <writer kiln++>
```

For each level L (22, 19) and each FORM below it runs these two commands. Reader and writer are copied to one path and
started from there, so only the bytes of the module file differ.

```
kiln++ -std=c++23 -w -fclang-compat=L FORM --precompile m.cppm -o m.pcm
kiln++ -v -std=c++23 -w -fclang-compat=L FORM -fmodule-file=m=m.pcm -S -emit-llvm use.cpp -o u.ll
```

## Result

Writer: main at 391fc8439. Reader: 10703d4cc (WP-5687 on WP-5584's ad27657cc, module constants version 13). A build of
WP-5584's 02c0bcdcf alone (constants version 12) as the reader prints the same output. ad27657cc alone was not run.

| level | FORM | own file: `read`, started | old file: `read`, started | what `-v` says about the image |
|---|---|---|---|---|
| 22 | (none) | 4, `u` | 3, `w` | nothing: no image is asked for |
| 22 | `-fkiln-bmi-image` | 4, `u` | 3, `w` | own: imported from the image; old: replayed, image version 231, expected 234 |
| 22 | `-fkiln-bmi-kind=2 -fkiln-bmi-image` | 4, `u` | 3, `w` | the same |
| 19 | (none) | 3, `w` | 3, `w` | nothing |
| 19 | `-fkiln-bmi-image` | 3, `w` | 3, `w` | own: imported from the image; old: replayed, image version 231, expected 234 |
| 19 | `-fkiln-bmi-kind=2 -fkiln-bmi-image` | 3, `w` | 3, `w` | the same |

`-fkiln-bmi-image` alone did write an image here: the `-v` line shows it for both writers.

clang 22 and clang 19, with their own module files: `read` is 4 and `u` is started. So kiln's own-file answer at level 19
is not clang 19's. That is a difference of the module unit itself, not of an old file: the same source without the module
lines gives 4 and `u` at level 19 too.

## What WP-5749 must show

The old file is refused as a whole, with a diagnostic and no IR, at both levels and in all three forms, and the file
rebuilt by the reader gives the own-file answer. Only level 22 shows a wrong value when the refusal is missing; at level
19 both files give the same answer, so there the refusal itself (exit code and diagnostic) is the only evidence.
With the refusal, `run.sh` prints `NOT COMPILED`, the exit code and the diagnostic in the "old" lines.
