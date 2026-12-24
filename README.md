# What still fails in WP-5613's generated programs

114 of the 9720 runs of two generated sets (45 programs with a lambda in one part of a declaration, 1170 over the arms
of the name printer) still stop with an error. Main 15068a2d8 fails in every one of these runs too. Each program below
is reduced from them by hand and is valid C++20 unless the table says otherwise: clang++ 22 and clang++ 19 accept it.

Results are from main 15068a2d8 and from the branch at 242281a4724fbe1b3fb525de466d6c705218a153, x86_64 target.
Backtraces are from a build of main 301d44dbb. Run each file with

    kiln++ -std=c++20 -fsyntax-only -fclang-compat=<22 or 19> <options> <file>

"dump" is `-fkiln-dump-written-refs`, "keys" is `-fkiln-written-ref-keys`.

| File | Level | Options | Main | Branch |
|---|---|---|---|---|
| `suspended-default-argument.cpp` | 22 | keys and dump | check error, exit 1 | the same |
| `suspended-local-class.cpp` | 22 | keys and dump | check error, exit 1 | the same |
| `suspended-constrained-lambda.cpp` | 22 | keys and dump | check error, exit 1 | the same |
| `rejected-link.cpp` | 22, 19 | keys and dump | check error, then a stack overflow, exit 134 | check error, exit 1 |
| `value-dependent.cpp` | 22, 19 | none needed | rejected, exit 1 | the same |
| `value-dependent-alias.cpp` | 22, 19 | none needed | rejected, exit 1 | the same |
| `value-dependent-level-19.cpp` | 19 | none needed | rejected, exit 1 | the same |
| `duplicate-error.cpp` (not valid) | 22 | keys | the error is printed twice | the same |

At the levels and options not listed, the first four files compile with exit 0 on both. `value-dependent-level-19.cpp`
compiles at level 22 on both.

## 1. "instantiation(s) or cache fill(s) with recording suspended": 92 runs

One cause. At level 22, an alias whose arguments were converted is substituted a second time for its key
(`replay_alias_key_root`), and recording is suspended while that runs. A lambda made there does work that counts as an
instantiation: default arguments, a local class, or a constraint that is checked. The three files show one each. A
backtrace at the counter goes through the replay in each form. The inner lambda of the generated programs is not
needed. An aligned parameter fails only when it has a default argument.

## 2. "selection attempt link ... rejected by sink": 16 runs

One cause. The type of a template template parameter's own parameter holds a lambda with a trailing return type. The
operator in that type is recorded for the function's key, and the table refuses the link because the owner does not
match. In all four generated programs and in the reduced one, the level 22 backtrace is the same. Level 19 prints the
same message; its path was not traced.

`rejected-link.cpp` is also the program in which main crashes and the branch stops with an internal check error. It is
one of 24 such runs: these 16, and 8 of class 1, where the generated file holds two failing declarations and only the
overflow is gone.

## 3. "atomic constraint ... is still value-dependent after substitution": 6 runs

Two causes.

- The error itself: a constrained generic lambda in the `noexcept` of a generic lambda that a template instantiates.
  No written-reference option is needed, and the program is rejected at both levels. `value-dependent.cpp` has it in a
  function, `value-dependent-alias.cpp` in an alias, as the generated programs do. `value-dependent-level-19.cpp` gets
  the same error from a call inside `sizeof` in the lambda's body, at level 19 only. That form is not one of the 6 runs,
  and whether it has the same cause is not established.
- Why the 6 runs were reported: with keys at level 22, the second substitution of class 1 prints the same error again.
  `duplicate-error.cpp` shows that with an ordinary error.
