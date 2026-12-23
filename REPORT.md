# WP-5769, step 1: report before code

Base: main 301d44dbb. Host x86_64 (no aarch64 run). `kiln 22` / `kiln 19` = main's release kiln++ with `-fclang-compat=22` / `19`.
Every cell: `<compiler> -std=c++20 -fsyntax-only file.cpp`. Compilers: clang 22.1.8, clang 19.1.7, g++ 13.3.0, g++ 14.2.0, g++ 16.1.0.
"throwaway" = main plus the uncommitted patch of section 9 (both levels give the same answer in every cell; one value is shown).

## 1. Answers first

1. **Reproduced** at levels 22 and 19, in C++17, 20, 23 and 26: kiln exits 0 without a word; clang 19 and 22 and g++ 13, 14, 16.1 reject.
2. **What is missed is one case:** the friend is instantiated with its class and the other declaration came BEFORE that instantiation (before or after the class template in the file, both forms).
   The other order (another declaration after the instantiation) is already diagnosed on main, for templates and functions.
3. **The second form is ill-formed by the text** (section 3), for functions as for function templates. clang 19 and 22 miss it when the friend's type is dependent or the other declaration
   stands after the class template; all three g++ reject it. clang itself rejects the same pair in the other order and in a non-template class, so its answer looks like an omission, not another reading (inferred from its answers, not read in its source).
4. **Never completed:** nothing is diagnosed, on main and with the throwaway.
5. **Design:** one check in the instantiation of a friend (`Substituter::function_decl`), about 120 lines with comments. Tried as a throwaway: every cell of the brief's table where the text requires a diagnostic gets one, no one-file program that
   clang 22 and g++ 14 both accept is newly rejected, the library headers and the conformance corpus give main's results (section 8).
6. **Three decisions needed** (section 8), and **four neighbouring faults** found, one of them larger than this package: main accepts `struct K { int m(int, int = 1, int); };` in silence (section 7).

## 2. The program of the brief

```
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int>&); struct E { int v; }; }
constexpr int x = sizeof(touch(acme::E{}));
int main() { return 7; }
```
- main, both levels, C++17/20/23/26: exit 0, no output.
- clang 22 and 19 (same text): `2:72: error: default arguments cannot be added to a function template that has already been declared`, `5:32: note: in instantiation of template class 'K<int>' requested here`,
  `1:23: note: previous template declaration is here`.
- g++ 13, 14, 16.1: `In instantiation of 'struct K<int>'`, `2:59: error: redeclaration of 'template<class U> int probe(U, int)' may not have default arguments [-fpermissive]` and
  `2:59: error: friend declaration of 'int probe(U, int)' specifies default arguments and isn't the only declaration [-fpermissive]`.
- throwaway: clang's error and notes at the same places, except that the note "in instantiation of template class 'K<int>' requested here" has NO file and line. That is a fault of main for every error in a class
  completed by an overload candidate (section 7, item 4).
- `E` in another namespace (no lookup by argument, `K<int>` never completed), and the program without `= 1`: accepted by all, throwaway included.

## 3. The text of the standard, per cell

The public draft could not be fetched from this host. The first quotation is the one in the brief. The others are from memory: please check their paragraph numbers before they go into public text.
- **[dcl.fct.default]/4:** "If a friend declaration D specifies a default argument expression, that declaration shall be a definition and there shall be no other declaration of the function or function template which is
  reachable from D or from which D is reachable." It names functions and function templates alike, and both orders. (C++17: "... shall be a definition and shall be the only declaration of the function or function template in the translation unit".)
- **[dcl.fct.default]/4**, first sentence: only for NON-template functions can a later declaration add default arguments. So the function template form is ill-formed twice.
- **[dcl.fct.default]/4:** a default argument shall not be redefined by a later declaration, not even to the same value (the cells where the other declaration has a default too).
- **[temp.inst]/3:** the implicit instantiation of a class template specialization instantiates the declarations of its friends, not their definitions; to decide whether an instantiated redeclaration is valid, a declaration that
  corresponds to a definition in the template counts as a definition. So D exists from the completion of `K<int>` on, and it is a definition.
- **[temp.res.general]/6:** a template for which no valid specialization can be generated, and which is not instantiated, is ill-formed, no diagnostic required. That is the never-completed class with a friend whose
  type does not depend on `T`. With `friend int probe(T, int = 1)` a valid specialization exists (`K<long>`), so the never-completed form is valid.

**Second form, decided:** `int probe(int, int);` + `template<class T> struct K { friend int probe(T, int = 1) { return 1; } };` + `K<int>` completed: ill-formed; a diagnostic is required. Not "valid".
"Later declaration" (`mid`: after the class template, before the completion): at the completion that declaration is reachable from D. `late`: D is reachable from it. Both ill-formed.

## 4. The brief's table

Kinds: `TD` friend function template definition, `FD` friend function definition with a type that does not depend on T, `FT` the same with a type that does; `TN`, `FN`, `FS` = the same three without a body.
Class: `N` not a template, `I` class template completed by `K<int> k;`, `U` class template never completed. Other declaration: `none`, `prior` (before the class), `mid` (after the class template, before `K<int> k;`; for N and U: after the class), `late` (after `K<int> k;`).
Pieces (one file = other / class / `K<int> k;` in the order of the cell, then `int main() { return 0; }`):
```
other, T*:  template<class U> int probe(U, int);          other, F*:  int probe(int, int);
TD:  [template<class T>] struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
FD:  [template<class T>] struct K { friend int probe(int, int = 1) { return 1; } };
FT:  template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
TN:  [template<class T>] struct K { template<class U> friend int probe(U, int = 1); };
FN:  [template<class T>] struct K { friend int probe(int, int = 1); };
FS:  template<class T> struct K { friend int probe(T, int = 1); };
```
Answers: `ADDED` = "default arguments cannot be added to a function template that has already been declared" (g++: "redeclaration ... may not have default arguments"); `ONLY` = "friend declaration specifying a default argument must be the only
declaration" (g++: "... isn't the only declaration"); `DEF` = "... must be a definition"; `REDEFARG` = redefinition of a default argument; `REDEF` = redefinition of the function; `MISSING` = missing default argument; `SPEC` = g++ "default arguments are not allowed in declaration of friend template specialization".

| cell | text | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | throwaway |
|---|---|---|---|---|---|---|---|---|---|
| TD-N-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| TD-N-prior | ill-formed | ONLY | ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ONLY |
| TD-N-mid | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| TD-I-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| TD-I-prior | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| TD-I-mid | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| TD-I-late | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| TD-U-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| TD-U-prior | ill-formed, no diagnostic required | ok | ok | ok | ok | ok | ok | ok | ok |
| TD-U-mid | ill-formed, no diagnostic required | ok | ok | ok | ok | ok | ok | ok | ok |
| FD-N-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| FD-N-prior | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| FD-N-mid | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| FD-I-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| FD-I-prior | ill-formed | ok | ok | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| FD-I-mid | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| FD-I-late | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| FD-U-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| FD-U-prior | ill-formed, no diagnostic required | ok | ok | ONLY | ONLY | ok | ok | ok | ok |
| FD-U-mid | ill-formed, no diagnostic required | ok | ok | ok | ok | ok | ok | ok | ok |
| FT-I-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| FT-I-prior | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| FT-I-mid | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| FT-I-late | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| FT-U-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| FT-U-prior | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| FT-U-mid | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| TN-N-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| TN-N-prior | ill-formed: no definition | ONLY | ONLY | ADDED+ONLY | ADDED+ONLY | DEF+ADDED+ONLY | DEF+ADDED+ONLY | DEF+ADDED+ONLY | ONLY |
| TN-N-mid | ill-formed: no definition | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY |
| TN-I-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| TN-I-prior | ill-formed: no definition | DEF | DEF | DEF+ADDED | DEF+ADDED | DEF+ADDED+ONLY | DEF+ADDED+ONLY | DEF+ADDED+ONLY | DEF+ADDED |
| TN-I-mid | ill-formed: no definition | DEF | DEF | DEF+ADDED | DEF+ADDED | DEF+ADDED+ONLY | DEF+ADDED+ONLY | DEF+ADDED+ONLY | DEF+ADDED |
| TN-I-late | ill-formed: no definition | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY |
| TN-U-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| TN-U-prior | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| TN-U-mid | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FN-N-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FN-N-prior | ill-formed: no definition | ONLY | ONLY | ONLY | ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | ONLY |
| FN-N-mid | ill-formed: no definition | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY |
| FN-I-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FN-I-prior | ill-formed: no definition | DEF | DEF | ONLY | ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF |
| FN-I-mid | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF |
| FN-I-late | ill-formed: no definition | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY |
| FN-U-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FN-U-prior | ill-formed: no definition | DEF | DEF | ONLY | ONLY | DEF | DEF | DEF | DEF |
| FN-U-mid | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FS-I-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FS-I-prior | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF |
| FS-I-mid | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF |
| FS-I-late | ill-formed: no definition | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY | DEF+ONLY |
| FS-U-none | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FS-U-prior | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| FS-U-mid | ill-formed: no definition | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |

Same answers in C++17, 23 and 26 for all these cells (g++ 13 has no `-std=c++26`; it was run to C++23).
Cells wrong on main (verdict): **TD-I-prior, TD-I-mid, FD-I-prior, FD-I-mid, FT-I-prior, FT-I-mid**. All six diagnosed by the throwaway. `FD-U-prior`: decision 1.
`TN-I-*`: main rejects already; the throwaway adds clang's second error.

## 5. More programs (attacks and context); programs in the appendix

| cell | text | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | throwaway |
|---|---|---|---|---|---|---|---|---|---|
| F-apart | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-block-extern | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ok |
| F-deleted-noother | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-deleted | ill-formed | other | other | other | other | ONLY | ONLY | ONLY | other |
| F-dependent-default | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-explicit-inst | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-extern-template | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-first-param | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-generic-lambda | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-in-namespace | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-in-template-body | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-inst-sizeof | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-late-definition | ill-formed | ONLY | ONLY | ONLY | ONLY | REDEF | REDEF | REDEF | ONLY |
| F-late-has-default | ill-formed | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY |
| F-late-inst-twice | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-late-other-is-friend | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-member-class | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-member-template | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-nondep-two-specs | ill-formed | ONLY | ONLY | REDEFARG+ONLY+REDEF | REDEFARG+ONLY+REDEF | REDEF | REDEF | REDEF | ONLY |
| F-nontemplate-friend-class-late | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-op-paren-late-inst-by-call | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-other-is-friend | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-other-namespace | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-overload-only | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-partial-spec | ill-formed | ok | ok | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-prior-default-friend-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-prior-has-default | ill-formed | ok | ok | REDEFARG | REDEFARG | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG |
| F-prior-is-definition | ill-formed | REDEF | REDEF | REDEF | REDEF | REDEF | REDEF | REDEF | ONLY+REDEF |
| F-prior-other-type | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-ref-only | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-requires-expr | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-sfinae | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-two-inst-same | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-two-specs-noother | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-two-specs-prior | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-valid-adl | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-apart | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-block-extern | valid (same as none) | ok | ok | ok | ok | ok | ok | ok | ok |
| T-dependent-default | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-explicit-inst-late | other question | other | other | other | other | ok | ok | ok | other |
| T-explicit-inst | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-explicit-spec-late | other question | other | other | ONLY | ONLY | ok | ok | ok | other |
| T-extern-template | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-first-param | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-in-namespace | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-in-template-body | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-inst-sizeof | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-late-definition | ill-formed | ONLY | ONLY | ONLY | ONLY | REDEF | REDEF | REDEF | ONLY |
| T-late-has-default | ill-formed | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | REDEFARG+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | REDEFARG+ONLY |
| T-late-inst-twice | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| T-late-other-is-friend | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| T-member-class | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-member-template | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-other-is-friend | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-other-namespace | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-overload-only | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-partial-spec | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-prior-default-friend-none | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-prior-diff-head | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-prior-has-default | ill-formed | ok | ok | REDEFARG | REDEFARG | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | REDEFARG |
| T-prior-is-definition | ill-formed | REDEF | REDEF | ADDED+REDEF | ADDED+REDEF | REDEF | REDEF | REDEF | ADDED+REDEF |
| T-ref-only | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-requires-expr | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-sfinae | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-two-inst-same | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-two-specs-noother | ill-formed | ONLY | ONLY | REDEFARG+ONLY+REDEF | REDEFARG+ONLY+REDEF | REDEF | REDEF | REDEF | ONLY |
| T-two-specs-prior | ill-formed | REDEF | REDEF | ADDED+REDEF | ADDED+REDEF | ADDED+ONLY+REDEF | ADDED+ONLY+REDEF | ADDED+ONLY+REDEF | ADDED+REDEF |
| T-valid-adl | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-valid-use | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| client-completed | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| client-noadl | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| client-nodefault | valid | ok | ok | ok | ok | ok | ok | ok | ok |

| cell | text | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | throwaway |
|---|---|---|---|---|---|---|---|---|---|
| F-adds-earlier | ill-formed | ok | ok | MISSING | MISSING | MISSING+REDEFARG+ONLY | MISSING+REDEFARG+ONLY | MISSING+REDEFARG+ONLY | ONLY |
| F-after-call | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-call-inst | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-deduced-op | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-extern-c | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-friend-default-then-friend | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-friend-then-friend-same-class | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-inline-ns | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-inst-at-end | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-inst-while-prior-later | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-local-class | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ok |
| F-member-friend-default | ill-formed | ONLY | ONLY | ONLY | ONLY | DEF | DEF | DEF | ONLY |
| F-member-friend-ok | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-pack-shift-valid | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-pack-shift | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-prior-in-K-list | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| F-qualified-inherited-ok | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-second-default | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-spec-friend-default | ill-formed | ok | ok | DEF | DEF | SPEC | SPEC | SPEC | ok |
| F-spec-friend-inherited-ok | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-tmember-friend-default | ill-formed | DEF | DEF | DEF | DEF | DEF | DEF | DEF | DEF |
| F-tmember-friend-ok | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| F-two-prior-nontempl | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| F-use-after | ill-formed | other | other | other | other | ONLY | ONLY | ONLY | ONLY+other |
| F-using | other error | other | other | other | other | other | other | other | other |
| F-void-ellipsis | ill-formed | ok | ok | ok | ok | ONLY | ONLY | ONLY | ONLY |
| T-adds-earlier | ill-formed | ok | ok | MISSING+ADDED | MISSING+ADDED | MISSING+ADDED+ONLY | MISSING+ADDED+ONLY | MISSING+ADDED+ONLY | ADDED |
| T-friend-default-then-friend-uninst | ill-formed, no diagnostic required | ok | ok | ok | ok | ok | ok | ok | ok |
| T-friend-default-then-friend | ill-formed | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY | ONLY |
| T-friend-then-friend-same-class | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-member-friend-ok | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-mixed-defaults | ill-formed | ok | ok | ADDED+REDEFARG | ADDED+REDEFARG | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+REDEFARG |
| T-named-nonfriend | ill-formed | ADDED | ADDED | ADDED | ADDED | ADDED | ADDED | ADDED | ADDED |
| T-named-nontempl | ill-formed | ONLY | ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ONLY |
| T-named | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-pack | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-prior-in-K-list | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-qualified-inherited-ok | valid | ok | ok | ok | ok | ok | ok | ok | ok |
| T-template-default-only | other error | other | other | other | other | ok | ok | ok | other |
| T-template-default-too | ill-formed | other | other | ADDED+other | ADDED+other | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED+other |
| T-two-defaults | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-two-prior | ill-formed | ok | ok | ADDED | ADDED | ADDED+ONLY | ADDED+ONLY | ADDED+ONLY | ADDED |
| T-use-after | ill-formed | other | other | ADDED+other | ADDED+other | ADDED+ONLY+other | ADDED+ONLY+other | ADDED+ONLY+other | ADDED+other |
| T-using | other error | other | other | other | other | other | other | other | other |

- **SFINAE** (`T-sfinae`, `F-sfinae`, `T-requires-expr`, `F-requires-expr`): completing the class inside a substitution or a requires-expression is a hard error with the throwaway, with clang's notes, not a deduction failure.
- **Two specializations** (`two-specs-*`, `F-nondep-two-specs`): without another declaration main's answer is unchanged. With one, each specialization gets clang's error, then main's redefinition error.
- **The apart rule** ([temp.friend]/9, `T-apart`, `F-apart`): a friend constrained on the class's parameters is its own function: accepted, as by all.
- Still accepted by the throwaway against the text: the block-scope declaration (`F-block-extern`, `F-local-class`; section 7 item 3) and `F-spec-friend-default` (item 2).

## 6. PCH and modules

T-* uses the TD class, F-* the FT class. `pA` both in the PCH, completed after it; `pB` class in the PCH; `pC` other declaration in the PCH; `pD` completed in the PCH, other declaration after; `pE` never completed. `mA` both exported by module m;
`mB` class in m, other declaration in the importer (two entities, attached to different modules); `mC` class in `extern "C++"` in m, other in the importer; `mD` no other declaration; `mE` other declaration in m, not exported (reachable, not visible);
`mF` never completed; `mG` as mC with the other declaration last. "image" = `-fkiln-bmi-image`. Commands: `-x c++-header` + `-include-pch`; `--precompile` + `-fmodule-file=m=`; g++ `-fmodules-ts` (14), `-fmodules` (16.1).

Main:

| cell | kiln 22 | kiln 22 image | kiln 19 | clang 22 | clang 19 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| T-pA | ok | n/a | ok | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-pB | ok | n/a | ok | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-pC | ok | n/a | ok | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-pD | rc1 only+ | n/a | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |
| T-pE | ok | n/a | ok | ok | ok | ok | ok |
| T-mA | ok | ok | ok | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-mB | rc1 declaration of 'probe' in module m follows declaration in the global m+ | rc1 declaration of 'probe' in module m follows declaration in the global m+ | rc1 declaration of 'probe' in module m follows declaration in the global m+ | rc1 added+ | rc1 added+ | rc1 conflicting declaration of ‘template<class U> int probe@m(U, int)’+ | rc1 conflicting declaration of ‘template<class U> int probe@m(U, int)’+ |
| T-mC | ok | ok | ok | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-mD | ok | ok | ok | ok | ok | ok | ok |
| T-mE | ok | ok | ok | ok | rc1 added+ | ok | rc1 G-may+G-only+ |
| T-mF | ok | ok | ok | ok | ok | ok | ok |
| T-mG | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |
| F-pA | ok | n/a | ok | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-pB | ok | n/a | ok | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-pC | ok | n/a | ok | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-pD | rc1 only+ | n/a | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |
| F-pE | ok | n/a | ok | ok | ok | ok | ok |
| F-mA | ok | ok | ok | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-mB | rc1 declaration of 'probe' in module m follows declaration in the global m+ | rc1 declaration of 'probe' in module m follows declaration in the global m+ | rc1 declaration of 'probe' in module m follows declaration in the global m+ | ok | ok | rc1 G-only+conflicting declaration of ‘int probe@m(int, int)’ in module ‘m+ | rc1 G-only+conflicting declaration of ‘int probe@m(int, int)’ in module ‘m+ |
| F-mC | ok | ok | ok | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-mD | ok | ok | ok | ok | ok | ok | ok |
| F-mE | ok | ok | ok | ok | ok | ok | rc1 G-only+ |
| F-mF | ok | ok | ok | ok | ok | ok | ok |
| F-mG | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |


Throwaway:

| cell | kiln 22 | kiln 22 image | kiln 19 | clang 22 | clang 19 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| T-pA | rc1 added+ | n/a | rc1 added+ | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-pB | rc1 added+ | n/a | rc1 added+ | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-pC | rc1 added+ | n/a | rc1 added+ | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-pD | rc1 only+ | n/a | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |
| T-pE | ok | n/a | ok | ok | ok | ok | ok |
| T-mA | rc1 added+ | rc1 added+ | rc1 added+ | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-mB | rc1 added+declaration of 'probe' in module m follows declaration in the global m+ | rc1 added+declaration of 'probe' in module m follows declaration in the global m+ | rc1 added+declaration of 'probe' in module m follows declaration in the global m+ | rc1 added+ | rc1 added+ | rc1 conflicting declaration of ‘template<class U> int probe@m(U, int)’+ | rc1 conflicting declaration of ‘template<class U> int probe@m(U, int)’+ |
| T-mC | rc1 added+ | rc1 added+ | rc1 added+ | rc1 added+ | rc1 added+ | rc1 G-may+G-only+ | rc1 G-may+G-only+ |
| T-mD | ok | ok | ok | ok | ok | ok | ok |
| T-mE | rc1 added+ | rc1 added+ | rc1 added+ | ok | rc1 added+ | ok | rc1 G-may+G-only+ |
| T-mF | ok | ok | ok | ok | ok | ok | ok |
| T-mG | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |
| F-pA | rc1 only+ | n/a | rc1 only+ | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-pB | rc1 only+ | n/a | rc1 only+ | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-pC | rc1 only+ | n/a | rc1 only+ | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-pD | rc1 only+ | n/a | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |
| F-pE | ok | n/a | ok | ok | ok | ok | ok |
| F-mA | rc1 only+ | rc1 only+ | rc1 only+ | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-mB | rc1 declaration of 'probe' in module m follows declaration in the global m+only+ | rc1 declaration of 'probe' in module m follows declaration in the global m+only+ | rc1 declaration of 'probe' in module m follows declaration in the global m+only+ | ok | ok | rc1 G-only+conflicting declaration of ‘int probe@m(int, int)’ in module ‘m+ | rc1 G-only+conflicting declaration of ‘int probe@m(int, int)’ in module ‘m+ |
| F-mC | rc1 only+ | rc1 only+ | rc1 only+ | ok | ok | rc1 G-only+ | rc1 G-only+ |
| F-mD | ok | ok | ok | ok | ok | ok | ok |
| F-mE | rc1 only+ | rc1 only+ | rc1 only+ | ok | ok | ok | rc1 G-only+ |
| F-mF | ok | ok | ok | ok | ok | ok | ok |
| F-mG | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 only+ | rc1 G-only+ | rc1 G-only+ |


- The answer is the same from a PCH, a replayed module and a declaration image as in one file. `mE` follows the text (reachable, not only visible): g++ 16.1 rejects both forms, clang 19 the template form; clang 22 and g++ 14 accept both.
- `mB`: main rejects already (declarations of one name attached to two modules); the throwaway adds the default-argument error to it. Step 2 should leave main's single error alone there.
- The same header class completed in two global module fragments and in the importer (4 import forms, replay and image): accepted, as by clang 22 and main (programs: probe directory, mod/gmf).
- **Older files** (a file written by main, read by the throwaway under the same path; `stale-files.sh`, both levels): module and image give the new error **(corrected 2026-12-23: true for the friend template; for the friend FUNCTION an image is read in silence like a PCH, and main's value of a constant comes through both: see README.md)**. A **PCH** in which main already completed `K<int>` is read in silence: the old answer stays until
  the PCH is rebuilt. If the class is not completed in the PCH, no difference. By the present rule: no guard, one line in the PR body, landing after WP-5749. No format number is needed (no new stored field).

## 7. Where the check is, and why the instantiation misses it (main 301d44dbb, crates/kiln_sema/src)

- Written friends: `Sema::check_friend_default_args` (class/friend.rs:200), called by `act_on_friend` only when `self.inst.stack.is_empty()` (class/friend.rs:1737-1739), that is never in an instantiation.
- Function templates in general: `check_added_default_args` (`sema_default_arg_added_template`, decl.rs:8041) is skipped for every friend (`&& !friend`, decl.rs:8038).
- A later declaration: `act_on_function` (decl.rs:8049-8058) looks at the PREVIOUS declaration (a hidden friend with a default). That is why the `late` cells are right.
- Removing the two conditions would not be enough: the instantiation (`Substituter::function_decl`, templ/subst/decls.rs:1203) declares the friend again from a declarator WITHOUT default arguments; they are attached
  afterwards by `defer_default_args` (decls.rs:1556), as pending ones. So `check_friend_default_args`, `check_added_default_args` and the redefinition check in `merge_default_args_in` all see a declaration without defaults. This also explains `*-prior-has-default`.
- Why the definition does not catch the non-dependent case either: in a class template the friend is matched against earlier declarations only through `pattern_friend_prev` and is not linked to them (decl.rs, "Using-declarators of the enclosing namespace").
- **Confirmed** by the throwaway: a check between the declaration and `defer_default_args`, comparing the pattern's defaults with `prev(f)`, changes exactly the cells above. (The statements on the two gates are readings of the code.)

**Neighbouring faults, not in this package unless you say so:**
1. **Accepts invalid, larger:** in a class, a parameter without a default after one with a default is not diagnosed, for member functions, constructors, static members and friends, template or not. `void m(int, int = 1, int);` at namespace scope is diagnosed. Also checked: `struct K { int m(int, int = 1, int c); };`, `struct K { static int m(int = 1, int c); };`, `struct K { K(int = 1, int c); };`: kiln accepts, clang 19, 22 and g++ 14 reject.
| program | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| missing-F-inst | ok | ok | MISSING | MISSING | MISSING | MISSING | MISSING |
| missing-F-nontemplate | ok | ok | MISSING | MISSING | MISSING | MISSING | MISSING |
| missing-F-uninst | ok | ok | MISSING | MISSING | MISSING | MISSING | MISSING |
| missing-T-inst | ok | ok | MISSING | MISSING | MISSING | MISSING | MISSING |
| missing-T-uninst | ok | ok | MISSING | MISSING | MISSING | MISSING | MISSING |
| missing-member-uninst | ok | ok | MISSING | MISSING | MISSING | MISSING | MISSING |
```
// ---- missing-F-inst
template<class T> struct K { friend int probe(T, int = 1, int) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- missing-F-nontemplate
struct K { friend int probe(int, int = 1, int) { return 1; } };
int main() { return 0; }

// ---- missing-F-uninst
template<class T> struct K { friend int probe(T, int = 1, int) { return 1; } };
int main() { return 0; }

// ---- missing-T-inst
template<class T> struct K { template<class U> friend int probe(U, int = 1, int) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- missing-T-uninst
template<class T> struct K { template<class U> friend int probe(U, int = 1, int) { return 1; } };
int main() { return 0; }

// ---- missing-member-uninst
template<class T> struct K { int probe(T, int = 1, int); };
int main() { return 0; }

```
2. **A friend that names a specialization** (`friend int probe<>(T, int = 3);`) with a default argument is accepted; [temp.friend] forbids it. It is a "friend without a body", so it touches the brief's third kind:
| program | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| specfriend-dependent-inst | ok | ok | DEF | DEF | SPEC | SPEC | SPEC |
| specfriend-dependent-uninst | ok | ok | DEF | DEF | SPEC | SPEC | SPEC |
| specfriend-nondep-uninst | ok | ok | ONLY | ONLY | SPEC | SPEC | SPEC |
| specfriend-nontemplate | ok | ok | ONLY | ONLY | SPEC | SPEC | SPEC |
```
// ---- specfriend-dependent-inst
template<class U> int probe(U, int);
template<class T> struct K { friend int probe<>(T, int = 3); };
K<int> k;
int main() { return 0; }

// ---- specfriend-dependent-uninst
template<class U> int probe(U, int);
template<class T> struct K { friend int probe<>(T, int = 3); };
int main() { return 0; }

// ---- specfriend-nondep-uninst
template<class U> int probe(U, int);
template<class T> struct K { friend int probe<>(int, int = 3); };
int main() { return 0; }

// ---- specfriend-nontemplate
template<class U> int probe(U, int);
struct K { friend int probe<>(int, int = 3); };
int main() { return 0; }

```
3. **A block-scope declaration before the friend:** `void f() { extern int probe(int, int); }` then `struct K { friend int probe(int, int = 1) { return 1; } };` (no template): clang 19 and 22 reject, main accepts. In the class template form g++ rejects, clang accepts. The redeclaration lookup of a friend does not see block-scope declarations.
4. **A note without a place:** a class completed while an overload candidate is tried gets `note: in instantiation of template class 'K<int>' requested here` with no file and line. Shown on main with a `static_assert(sizeof(T) == 0);` in `K` in the program of section 2; clang: `5:32`. Reading: overload/ics.rs, overload/udc.rs and others pass `Loc::INVALID`.

## 8. Design for step 2

One function beside `friend_definition` in templ/subst/decls.rs, called in `function_decl` when the instantiated declaration is a friend, before `friend_definition` (so clang's order: this error, then "redefinition") and before `defer_default_args`:
- nothing if `f` is invalid or has no previous declaration; the pattern itself and friends of the same pattern from other specializations are passed over (they were reported themselves, and clang's note names the written declaration);
- only default arguments the pattern WRITES count. A qualified friend (`friend int A::m(int);`, `friend int ::probe(int, int);`) is linked to its target and carries inherited ones. **My first version rejected these valid programs** (`F-member-friend-ok`, `F-qualified-inherited-ok`); the version in section 9 does not. Both become tests;
- per parameter (packs paired as expanded): previous declaration has a default: `sema_default_arg_redefinition`; else a function template: `sema_default_arg_added_template`, at the parameter; else, for a function whose pattern has a body: `sema_friend_decl_with_def_arg_redeclared`, once, at the name. No new diagnostic id;
- after an error the friend does not take the pattern's defaults, so later specializations and calls do not report it again.

| risk | state |
|---|---|
| valid program newly rejected | none among the 48 programs of the tables of sections 4 and 5 cells that clang 22 and g++ 14 both accept; in the module table one, `mE` (rejected by the text and g++ 16.1); inherited defaults, constrained friends, overloads, other namespaces, two uses of one specialization: accepted |
| rejected where clang accepts (function form) | on purpose, by the text; needs a row in docs/status/deviations.md and kiln-only test twins (`skip(clang)`) |
| SFINAE | hard error, clang's notes |
| PCH / modules | same answer in all forms; older PCH: section 6 |
| library headers | 64 runs, main and throwaway byte-identical: every standard header in one unit, and the same with about 60 library class templates completed (containers, iterators, distributions, engines, smart pointers, regex, ranges); libstdc++ 13, 14, 16.1 and libc++ 22 (at level 19: libc++ 19 headers); C++17, 20, 23, 26; levels 22 and 19 (`-fclang-compat`; the LLVM 19 tree only for the libc++ runs). Main itself reports errors in 22 of the 64 (some headers at some levels); they are the same errors |
| conformance corpus | tests/conformance, 10489 tests, the runner of main at its defaults (C++26 without a `std` line), `KILN_ORACLE=22` and `=19`, `--no-oracle -j 8`: every test has the same verdict with main and with the throwaway. In absolute numbers both have 321 (22) and 319 (19) FAIL: with this command and on this host main has them too; I did not look into them. No oracle comparison, no tests/stress, no tests/differential |

**Decisions needed**
1. `FD-U-prior`: class never completed, friend type not dependent, earlier declaration. clang 19 and 22 reject at the class template; all g++ accept; the text requires no diagnostic. Your DONE line says nothing is diagnosed while the class is never completed. Proposal: follow DONE, stay silent.
2. The function form: diagnose with the text and g++ against clang 19 and 22, at both levels, with a deviations row. Proposal: yes (the brief points there).
3. Item 2 of section 7 (`friend int probe<>(T, int = 3);`): in this package or its own? Proposal: its own, together with nothing else; items 1, 3 and 4 their own as well, item 1 first. Item 4 decides whether "with the instantiation note chain" of DONE is fully met for the program of the brief: the note is there, its place is not.

Not asked for but seen: for a function template friend in a NON-template class (`TD-N-prior`, `TN-N-prior`) clang gives `ADDED` and `ONLY`, main only `ONLY`. Same verdict; I would leave it.

**Not run / not proved:** no debug build and no test of any crate (no cargo test); aarch64; written-references dumps, census and entry-cost tables; clang's reasons are not read in its source; the paragraph numbers of section 3 except the brief's quotation.

## 9. The throwaway change (not committed)

```diff
diff --git a/crates/kiln_sema/src/templ/subst/decls.rs b/crates/kiln_sema/src/templ/subst/decls.rs
index 6fc1df1f2..0426402fa 100644
--- a/crates/kiln_sema/src/templ/subst/decls.rs
+++ b/crates/kiln_sema/src/templ/subst/decls.rs
@@ -1540,10 +1540,12 @@ impl Substituter<'_, '_, '_> {
             let args = self.args.clone();
             self.record_member_constraints(f, d, args, loc)?;
         }
+        let mut drop_defaults = false;
         if friend.is_some() {
             // [dcl.contract.func]/7 on the redeclaration it now is: a
             // parameter of dependent type was not checked on the pattern.
             self.sema.check_friend_post_params(f);
+            drop_defaults = self.check_friend_defaults(d, f);
             self.friend_definition(f, d);
         }
         // Defined in its class: inline before its body is instantiated.
@@ -1553,7 +1555,9 @@ impl Substituter<'_, '_, '_> {
                 .decls
                 .mark_function(f, kiln_ast::decl::FnSpec::new().with_implicit_inline(true));
         }
-        self.defer_default_args(d, f);
+        if !drop_defaults {
+            self.defer_default_args(d, f);
+        }
         if local_exc {
             self.push_local_late(super::local::LocalLate::ExcSpec { pat: d, f });
         }
@@ -1578,6 +1582,124 @@ impl Substituter<'_, '_, '_> {
         Ok(r)
     }
 
+    /// [dcl.fct.default]/4: a friend declaration that specifies a default
+    /// argument is a definition and the only declaration of its function
+    /// or function template. `f`, instantiated from the pattern `pat`
+    /// with this class, redeclares an earlier declaration. (A later
+    /// redeclaration of `f` is reported by `act_on_function`, a friend
+    /// that is no definition where the pattern was written.)
+    /// True if reported; `f` then takes no default of the pattern's.
+    fn check_friend_defaults(&mut self, pat: DeclId, f: DeclId) -> bool {
+        let Some(mut prev) = self.sema.ast.prev(f) else { return false };
+        if self.sema.ast.decls.get(f).has(DeclFlags::INVALID) {
+            return false;
+        }
+        // The pattern itself (a qualified friend's is in the chain) and
+        // another specialization's friend from it, reported itself, are
+        // passed over: the declaration before them is compared and named.
+        while prev == pat || self.sema.ast.instantiated_from(prev) == Some(pat) {
+            let Some(p) = self.sema.ast.prev(prev) else { return false };
+            prev = p;
+        }
+        let params = |s: &Self, x: DeclId| -> Vec<DeclId> {
+            s.sema
+                .ast
+                .decls
+                .function(x)
+                .map(|fd| s.sema.ast.lists.iter::<DeclId>(fd.params).collect())
+                .unwrap_or_default()
+        };
+        let (pp, fp, olds) = (params(self, pat), params(self, f), params(self, prev));
+        // The parameters whose default the pattern itself writes: one that
+        // redeclares (a qualified friend) inherits the others.
+        let before = self.sema.ast.prev(pat).map(|p| params(self, p)).unwrap_or_default();
+        let written: Vec<DeclId> = pp
+            .iter()
+            .enumerate()
+            .filter(|&(i, &a)| {
+                self.default_source(pat, a).is_some()
+                    && !before.get(i).is_some_and(|&p| self.sema.param_has_default(p))
+            })
+            .map(|(_, &a)| a)
+            .collect();
+        if written.is_empty() {
+            return false;
+        }
+        let saved: Vec<_> = pp.iter().map(|&a| (a, self.locals.get(&a).copied())).collect();
+        let pairs = self.param_pairs(&pp, &fp);
+        for (a, old) in saved {
+            match old {
+                Some(v) => self.locals.insert(a, v),
+                None => self.locals.remove(&a),
+            };
+        }
+        let template = self.sema.ast.described_template(f).is_some();
+        let (mut added, mut redefined, mut reported) = (false, false, false);
+        for (a, b) in pairs {
+            if !written.contains(&a) {
+                continue;
+            }
+            let at = self.sema.ast.decls.get(a).loc();
+            let old = fp.iter().position(|&x| x == b).and_then(|i| olds.get(i).copied());
+            if let Some(o) = old.filter(|&o| self.sema.param_has_default(o)) {
+                let note = self.sema.diag(
+                    kiln_diag::DiagId::note_previous_definition,
+                    self.sema.ast.decls.get(o).loc(),
+                );
+                let m = self.sema.diag(kiln_diag::DiagId::sema_default_arg_redefinition, at);
+                self.sema.emit(m.with_note(note));
+                redefined = true;
+                reported = true;
+            } else if template {
+                let note = self
+                    .sema
+                    .diag(
+                        kiln_diag::DiagId::note_template_prev_declaration,
+                        self.sema.ast.decls.get(prev).loc(),
+                    )
+                    .arg(0u8);
+                let m = self.sema.diag(kiln_diag::DiagId::sema_default_arg_added_template, at);
+                self.sema.emit(m.with_note(note));
+                reported = true;
+            } else {
+                added = true;
+            }
+        }
+        let defined = self.sema.ast.decls.function(pat).is_some_and(|x| x.body.is_some())
+            || self.sema.delayed_bodies.contains(&pat);
+        if added && !redefined && defined {
+            let at = self.sema.ast.decls.get(f).loc();
+            let m = self.sema.diag(kiln_diag::DiagId::sema_friend_decl_with_def_arg_redeclared, at);
+            let m = self.sema.note_prev(m, prev, false);
+            self.sema.emit(m);
+            reported = true;
+        }
+        reported
+    }
+
+    /// Where the default argument of parameter `a` of pattern `pat` comes
+    /// from, if it has one: a parameter whose default is itself pending
+    /// names the original pattern's.
+    fn default_source(&self, pat: DeclId, a: DeclId) -> Option<(DeclId, DeclId)> {
+        if let Some(&src) = self.sema.inst.lazy_defaults.get(&a) {
+            return Some(src);
+        }
+        if self.sema.unparsed_default_args.contains_key(&a)
+            || self.sema.image_texprs.pending_defaults.contains(&a)
+        {
+            return Some((pat, a));
+        }
+        self.sema
+            .ast
+            .decls
+            .param(a)
+            .and_then(|x| x.default_arg)
+            .filter(|&e| {
+                self.sema.ast.exprs.get(e).kind() != kiln_ast::expr::ExprKind::CXXDefaultArgExpr
+            })
+            .map(|_| (pat, a))
+    }
+
     /// A friend defined in the class: its definition is instantiated
     /// from the pattern `d` when used ([temp.inst]/4, clang's
     /// `isThisDeclarationInstantiatedFromAFriendDefinition`).

```

## Appendix: programs of section 5

```
// ---- B-F-apart
int probe(int, int);
template<class T> struct K { friend int probe(int, int = 1) requires (sizeof(T) > 0) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-block-extern
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
void f() { extern int probe(int, int); }
K<int> a;
int main() { return 0; }

// ---- B-F-deleted-noother
template<class T> struct K { friend int probe(T, int = 1) = delete; };
K<int> a;
int main() { return 0; }

// ---- B-F-deleted
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) = delete; };
K<int> a;
int main() { return 0; }

// ---- B-F-dependent-default
int probe(int, int);
template<class T> struct K { friend int probe(T, int = T()) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-explicit-inst
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
template struct K<int>;
int main() { return 0; }

// ---- B-F-extern-template
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
extern template struct K<int>;
int main() { return 0; }

// ---- B-F-first-param
int probe(int, int, int);
template<class T> struct K { friend int probe(T, int, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-generic-lambda
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
auto l = [](auto x) { K<decltype(x)> k; return 0; };
int z = l(1);
int main() { return 0; }

// ---- B-F-in-namespace
namespace n {
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
}
n::K<int> a;
int main() { return 0; }

// ---- B-F-in-template-body
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
template<class X> int g() { K<X> k; return 0; }
int z = g<int>();
int main() { return 0; }

// ---- B-F-inst-sizeof
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
int s = sizeof(K<int>);
int main() { return 0; }

// ---- B-F-late-definition
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int probe(int, int) { return 2; }
int main() { return 0; }

// ---- B-F-late-has-default
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int probe(int, int = 2);
int main() { return 0; }

// ---- B-F-late-inst-twice
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int probe(int, int);
int probe(int, int);
int main() { return 0; }

// ---- B-F-late-other-is-friend
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
struct Z { friend int probe(int, int);
};
int main() { return 0; }

// ---- B-F-member-class
int probe(int, int);
template<class T> struct K { struct In { friend int probe(T, int = 1) { return 1; } }; In i; };
K<int> a;
int main() { return 0; }

// ---- B-F-member-template
int probe(int, int);
template<class V> struct O { template<class T> struct K { friend int probe(T, int = 1) { return 1; } }; };
O<char>::K<int> a;
int main() { return 0; }

// ---- B-F-nondep-two-specs
template<class T> struct K { friend int probe(int, int = 1) { return 1; } };
K<int> a; K<long> b;
int main() { return 0; }

// ---- B-F-nontemplate-friend-class-late
struct K { friend int probe(K, int x = 7) { return x; } };
int probe(K, int);
int main() { return 0; }

// ---- B-F-op-paren-late-inst-by-call
template<class T> struct K { friend int probe(K, int x = 7) { return x; } };
K<int> k;
int probe(K<int>, int);
int main() { return probe(k) - 7; }

// ---- B-F-other-is-friend
struct Z { friend int probe(int, int);
};
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-other-namespace
int probe(int, int);
namespace n {
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
}
n::K<int> a;
int main() { return 0; }

// ---- B-F-overload-only
int probe(int, long);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-partial-spec
int probe(int, int);
template<class T> struct K;
template<class T> struct K<T*> { friend int probe(int, int = 1) { return 1; } };
K<int*> a;
int main() { return 0; }

// ---- B-F-prior-default-friend-none
int probe(int, int = 2);
template<class T> struct K { friend int probe(T, int) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-prior-has-default
int probe(int, int = 2);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-prior-is-definition
int probe(int, int) { return 2; }
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-F-prior-other-type
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<long> a;
int main() { return 0; }

// ---- B-F-ref-only
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
void h(K<int>*);
void h2(const K<int>&);
int main() { return 0; }

// ---- B-F-requires-expr
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
template<class X> constexpr bool q = requires { sizeof(K<X>); };
static_assert(q<int>);
int main() { return 0; }

// ---- B-F-sfinae
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
template<class X, int = sizeof(K<X>)> char s(int);
template<class X> long s(...);
int z = sizeof(s<int>(0));
int main() { return 0; }

// ---- B-F-two-inst-same
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a; K<int> b;
int c = sizeof(K<int>);
int main() { return 0; }

// ---- B-F-two-specs-noother
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a; K<long> b;
int main() { return 0; }

// ---- B-F-two-specs-prior
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> a; K<long> b;
int main() { return 0; }

// ---- B-F-valid-adl
template<class T> struct K { friend int probe(K, int x = 7) { return x; } };
int main() { return probe(K<int>{}) - 7 + probe(K<long>{}, 3) - 3; }

// ---- B-T-apart
template<class T> concept C = true;
template<class U> int probe(U, int);
template<class T> struct K { template<class U> requires (sizeof(T) > 0) friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-block-extern
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-dependent-default
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = T()) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-explicit-inst-late
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
template int probe(char, int);
int main() { return 0; }

// ---- B-T-explicit-inst
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
template struct K<int>;
int main() { return 0; }

// ---- B-T-explicit-spec-late
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
template<> int probe(char, int);
int main() { return 0; }

// ---- B-T-extern-template
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
extern template struct K<int>;
int main() { return 0; }

// ---- B-T-first-param
template<class U> int probe(U, int, int);
template<class T> struct K { template<class U> friend int probe(U, int, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-in-namespace
namespace n {
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
}
n::K<int> a;
int main() { return 0; }

// ---- B-T-in-template-body
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
template<class X> int g() { K<X> k; return 0; }
int z = g<int>();
int main() { return 0; }

// ---- B-T-inst-sizeof
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
int s = sizeof(K<int>);
int main() { return 0; }

// ---- B-T-late-definition
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
template<class U> int probe(U, int) { return 2; }
int main() { return 0; }

// ---- B-T-late-has-default
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
template<class U> int probe(U, int = 2);
int main() { return 0; }

// ---- B-T-late-inst-twice
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
template<class U> int probe(U, int);
template<class U> int probe(U, int);
int main() { return 0; }

// ---- B-T-late-other-is-friend
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
struct Z { template<class U> friend int probe(U, int);
};
int main() { return 0; }

// ---- B-T-member-class
template<class U> int probe(U, int);
template<class T> struct K { struct In { template<class U> friend int probe(U, int = 1) { return 1; } }; In i; };
K<int> a;
int main() { return 0; }

// ---- B-T-member-template
template<class U> int probe(U, int);
template<class V> struct O { template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } }; };
O<char>::K<int> a;
int main() { return 0; }

// ---- B-T-other-is-friend
struct Z { template<class U> friend int probe(U, int);
};
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-other-namespace
template<class U> int probe(U, int);
namespace n {
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
}
n::K<int> a;
int main() { return 0; }

// ---- B-T-overload-only
template<class U> int probe(U, long);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-partial-spec
template<class U> int probe(U, int);
template<class T> struct K;
template<class T> struct K<T*> { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int*> a;
int main() { return 0; }

// ---- B-T-prior-default-friend-none
template<class U> int probe(U, int = 2);
template<class T> struct K { template<class U> friend int probe(U, int) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-prior-diff-head
template<class U, class V> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-prior-has-default
template<class U> int probe(U, int = 2);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-prior-is-definition
template<class U> int probe(U, int) { return 2; }
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a;
int main() { return 0; }

// ---- B-T-ref-only
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
void h(K<int>*);
void h2(const K<int>&);
int main() { return 0; }

// ---- B-T-requires-expr
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
template<class X> constexpr bool q = requires { sizeof(K<X>); };
static_assert(q<int>);
int main() { return 0; }

// ---- B-T-sfinae
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
template<class X, int = sizeof(K<X>)> char s(int);
template<class X> long s(...);
int z = sizeof(s<int>(0));
int main() { return 0; }

// ---- B-T-two-inst-same
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a; K<int> b;
int c = sizeof(K<int>);
int main() { return 0; }

// ---- B-T-two-specs-noother
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a; K<long> b;
int main() { return 0; }

// ---- B-T-two-specs-prior
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> a; K<long> b;
int main() { return 0; }

// ---- B-T-valid-adl
template<class T> struct K { template<class U> friend int probe(K, U, int x = 7) { return x; } };
int main() { return probe(K<int>{}, 1) - 7 + probe(K<long>{}, 1, 3) - 3; }

// ---- B-T-valid-use
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
int f(K<int> k) { return 0; }
int main() { return 0; }

// ---- B-client-completed
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int>&); struct E { int v; }; }
constexpr int x = sizeof(touch(acme::E{}));
int main() { return 7; }

// ---- B-client-noadl
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int>&); }
namespace other { struct E { int v; }; }
constexpr int x = sizeof(touch(other::E{}));
int main() { return 7; }

// ---- B-client-nodefault
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int>&); struct E { int v; }; }
constexpr int x = sizeof(touch(acme::E{}));
int main() { return 7; }

// ---- F-adds-earlier
int probe(int, int, int = 5);
template<class T> struct K { friend int probe(T, int = 1, int) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-after-call
template<class T> struct K { friend int probe(K, int = 1) { return 1; } };
template<class T> int g() { return probe(K<T>{}); }
int main() { return g<int>() - 1; }

// ---- F-call-inst
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
int probe2 = probe(1, sizeof(K<int>));
int main() { return 0; }

// ---- F-deduced-op
struct P {}; bool operator==(P, P);
template<class T> struct K { friend bool operator==(T, P) { return true; } };
K<int> k;
int main() { return 0; }

// ---- F-extern-c
extern "C" int probe(int, int);
extern "C" { }
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-friend-default-then-friend
template<class T> struct K { friend int probe(T, int = 1) { return 1; } friend int probe(T, int); };
K<int> k;
int main() { return 0; }

// ---- F-friend-then-friend-same-class
template<class T> struct K { friend int probe(T, int); friend int probe(T, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-inline-ns
namespace n { inline namespace v { int probe(int, int); } }
namespace n { template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> k; }
int main() { return 0; }

// ---- F-inst-at-end
template<class T> struct K { friend int probe(T, int = 1) { return 1; } static int s; };
template<class T> int K<T>::s = 0;
int probe(int, int);
template<class X> int g(X) { return K<X>::s; }
int main() { return g(1); }

// ---- F-inst-while-prior-later
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
template<class X> int g() { return sizeof(K<X>); }
int z = g<int>();
int probe(int, int);
int main() { return 0; }

// ---- F-local-class
int f() { int probe(int, int); struct L { }; return 0; }
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-member-friend-default
struct A { int m(int); };
template<class T> struct K { friend int A::m(int = 3); };
K<int> k;
int main() { return 0; }

// ---- F-member-friend-ok
struct A { int m(int = 3); };
template<class T> struct K { friend int A::m(int); };
K<int> k; K<long> l;
int main() { return 0; }

// ---- F-pack-shift-valid
template<class... W> struct K { friend int probe(K, W..., int x = 1) { return x; } };
K<char, char> k; K<> k0;
int main() { return probe(k, 0, 0) - probe(k0); }

// ---- F-pack-shift
int probe(int, char, char, int);
template<class... W> struct K { friend int probe(int, W..., int = 1) { return 1; } };
K<char, char> k;
int main() { return 0; }

// ---- F-prior-in-K-list
template<class T> struct K;
int probe(K<int>, int);
template<class T> struct K { friend int probe(K, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-qualified-inherited-ok
int probe(int, int = 2);
template<class T> struct K { friend int ::probe(int, int); };
K<int> k;
int main() { return 0; }

// ---- F-second-default
int probe(int, int = 1, int = 2);
template<class T> struct K { friend int probe(T, int, int) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-spec-friend-default
template<class U> int probe(U, int);
template<class T> struct K { friend int probe<>(T, int = 3); };
K<int> k;
int main() { return 0; }

// ---- F-spec-friend-inherited-ok
template<class U> int probe(U, int = 3);
template<class T> struct K { friend int probe<>(T, int); };
K<int> k;
int main() { return 0; }

// ---- F-tmember-friend-default
template<class X> struct A { int m(int); };
template<class T> struct K { friend int A<T>::m(int = 3); };
K<int> k;
int main() { return 0; }

// ---- F-tmember-friend-ok
template<class X> struct A { int m(int = 3); };
template<class T> struct K { friend int A<T>::m(int); };
K<int> k; K<long> l;
int main() { return 0; }

// ---- F-two-prior-nontempl
int probe(int, int);
int probe(int, int);
struct K { friend int probe(int, int = 1) { return 1; } };
int main() { return 0; }

// ---- F-use-after
int probe(int, int);
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> k;
int main() { return probe(1) + probe(2, 3) - 2; }

// ---- F-using
namespace n { int probe(int, int); }
using n::probe;
template<class T> struct K { friend int probe(T, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- F-void-ellipsis
int probe(int, int, ...);
template<class T> struct K { friend int probe(T, int = 1, ...) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-adds-earlier
template<class U> int probe(U, int, int = 5);
template<class T> struct K { template<class U> friend int probe(U, int = 1, int) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-friend-default-then-friend-uninst
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } template<class U> friend int probe(U, int); };
int main() { return 0; }

// ---- T-friend-default-then-friend
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } template<class U> friend int probe(U, int); };
K<int> k;
int main() { return 0; }

// ---- T-friend-then-friend-same-class
template<class T> struct K { template<class U> friend int probe(U, int); template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-member-friend-ok
struct A { template<class U> int m(U, int = 3); };
template<class T> struct K { template<class U> friend int A::m(U, int); };
K<int> k; K<long> l;
int main() { return 0; }

// ---- T-mixed-defaults
template<class U> int probe(U, int, int = 5);
template<class T> struct K { template<class U> friend int probe(U, int = 1, int = 2) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-named-nonfriend
template<class U> int probe(U, int);
template<class U> int probe(U, int xyz = 1);
int main() { return 0; }

// ---- T-named-nontempl
template<class U> int probe(U, int);
struct K { template<class U> friend int probe(U, int xyz = 1) { return 1; } };
int main() { return 0; }

// ---- T-named
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int xyz = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-pack
template<class U, class... V> int probe(U, V..., int);
template<class T, class... W> struct K { template<class U, class... V> friend int probe(U, V..., int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-prior-in-K-list
template<class T> struct K;
template<class T> int probe(K<T>, int);
template<class T> struct K { friend int probe(K, int = 1) { return 1; } };
K<int> k;
int main() { return probe(k) - 1; }

// ---- T-qualified-inherited-ok
template<class U> int probe(U, int = 2);
template<class T> struct K { template<class U> friend int ::probe(U, int); };
K<int> k;
int main() { return 0; }

// ---- T-template-default-only
template<class U> int probe(U, int);
template<class T> struct K { template<class U = int> friend int probe(U, int) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-template-default-too
template<class U> int probe(U, int);
template<class T> struct K { template<class U = int> friend int probe(U, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-two-defaults
template<class U> int probe(U, int, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1, int = 2) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-two-prior
template<class U> int probe(U, int);
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

// ---- T-use-after
template<class U> int probe(U, int);
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> k;
int main() { return probe(1) + probe(2, 3) - 2; }

// ---- T-using
namespace n { template<class U> int probe(U, int); }
using n::probe;
template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };
K<int> k;
int main() { return 0; }

```

## Appendix: generator of the PCH and module programs

```
TD='template<class T> struct K { template<class U> friend int probe(U, int = 1) { return 1; } };'
FT='template<class T> struct K { friend int probe(T, int = 1) { return 1; } };'
TP='template<class U> int probe(U, int);'; FP='int probe(int, int);'
MAIN='int main() { return 0; }'
for k in T F; do
 if [ $k = T ]; then C=$TD; P=$TP; else C=$FT; P=$FP; fi
 mkdir -p $k; cd $k
 # PCH: header h, user u
 printf '%s\n' "$P" "$C" > pA.h;  printf '%s\n' 'K<int> k;' "$MAIN" > pA.cpp          # both in the PCH
 printf '%s\n' "$C" > pB.h;       printf '%s\n' "$P" 'K<int> k;' "$MAIN" > pB.cpp      # class in the PCH, other after it
 printf '%s\n' "$P" > pC.h;       printf '%s\n' "$C" 'K<int> k;' "$MAIN" > pC.cpp      # other in the PCH
 printf '%s\n' "$C" 'inline K<int> k;' > pD.h; printf '%s\n' "$P" "$MAIN" > pD.cpp     # completed in the PCH, other later
 printf '%s\n' "$P" "$C" > pE.h;  printf '%s\n' "$MAIN" > pE.cpp                       # never completed
 # modules
 printf '%s\n' 'export module m;' "export $P" "export $C" > mA.cppm; printf '%s\n' 'import m;' 'K<int> k;' "$MAIN" > mA.cpp   # both in m
 printf '%s\n' 'export module m;' "export $C" > mB.cppm; printf '%s\n' 'import m;' "$P" 'K<int> k;' "$MAIN" > mB.cpp         # class in m, other in importer (other entity: attached elsewhere)
 printf '%s\n' 'export module m;' "extern \"C++\" { export $C }" > mC.cppm; printf '%s\n' 'import m;' "$P" 'K<int> k;' "$MAIN" > mC.cpp  # class of the global module
 printf '%s\n' 'export module m;' "export $C" 'export inline K<int> k;' > mD.cppm; printf '%s\n' 'import m;' "$MAIN" > mD.cpp # valid
 printf '%s\n' 'export module m;' "$P" "export $C" > mE.cppm; printf '%s\n' 'import m;' 'K<int> k;' "$MAIN" > mE.cpp  # other not exported, reachable
 printf '%s\n' 'export module m;' "$P" "export $C" > mF.cppm; printf '%s\n' 'import m;' "$MAIN" > mF.cpp  # never completed
 printf '%s\n' 'export module m;' "extern \"C++\" { export $C }" > mG.cppm; printf '%s\n' 'import m;' 'K<int> k;' "$P" "$MAIN" > mG.cpp  # global module, later
 cd ..
done

```
