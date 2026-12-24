# WP-5903 step 1: attributes on block-scope and friend declarations reach the function's definition

Report only, no product code. Kiln = main at 391fc8439; the two landings up to 27ffcc88e change `requal.rs`, `written_refs.rs`, spec and
tests only, no attribute path. x86_64 Linux; `-std=c++20`, C `-std=gnu17`; clang 22 and 19, kiln `-fclang-compat=22` and `19`,
g++ 13, 14, 16.1. One program per compiler run. "Reading" = read in the source, not proved by a run.

## 1. What goes wrong, worst first

All of these take the attribute from a template body that is NEVER instantiated. Exit codes: kiln22 clang22 kiln19 clang19 g++13 g++14 g++16.1

    // noret.cpp: kiln crashes                        -O0: 139 3 139 3 3 3 3    -O2: 48 3 48 3 3 3 3
    int f();
    template <class T> int never() { __attribute__((noreturn)) int f(); return f(); }
    int f() { return 1; }
    int main() { f(); return 3; }

    // constfn.cpp: kiln computes a wrong result       -O0: 2 everywhere        -O2: 0 2 0 2 2 2 2
    int n = 0;
    __attribute__((noinline)) int f();
    template <class T> int never() { __attribute__((const)) int f(); return f(); }
    int g() { return f() + f(); }
    __attribute__((noinline)) int f() { return ++n; }
    int main() { g(); return n; }

    // runbefore.cpp: kiln runs f before main          50 7 50 7 7 7 7
    int n = 7;
    int f();
    template <class T> int never() { __attribute__((constructor)) int f(); return f(); }
    int f() { n = 50; return 1; }
    int main() { return n; }

    // weakundef.cpp: f is defined nowhere. kiln links silently (exit 5, `f` WEAK UND); every other compiler: undefined reference to `f()'
    int f();
    template <class T> int never() { __attribute__((weak)) int f(); return f(); }
    int main(int c, char **) { if (c > 1) return f(); return 5; }

The same with an ordinary (not template) block:

    // noretblock.cpp                                  -O0: 139 3 139 3 3 3 3    -O2: 64 3 64 3 3 3 3
    int f();
    void other() { __attribute__((noreturn)) int f(); }
    int f() { return 1; }
    int main() { f(); return 3; }

    // runblock.cpp, C++: 50 7 50 7 7 7 7      the same text as C: 50 7 50 7 50 50 50   (gcc has kiln's answer in C only)
    int n = 7; int f(); int g() { __attribute__((constructor)) int f(); return 0; } int f() { n = 50; return 1; } int main() { return n; }

    // aliasblock.cpp + a second file defining `extern "C" int f() { return 1; }`: kiln: multiple definition; the others: 1
    extern "C" int t0() { return 7; }
    extern "C" int f();
    int u() { extern __attribute__((alias("t0"))) int f(); return 0; }
    int main() { return f(); }

Valid code REJECTED: 11 of 64 diagnostic programs (`cf.txt`): kiln errors, clang accepts. Form: `int f();`, then attribute 1 in a block, a friend or an
uninstantiated template, then attribute 2 at namespace scope, then the definition. asm label L/M (block, template), visibility hidden/default,
hot/cold, target avx2/sse4.2 (block, friend, template each). `unavailable` and `naked` too: written in a block they make a use, or the ordinary body, an error.
Two programs the other way (clang rejects, kiln accepts): `friend int f() __asm__("L"); int f() __asm__("M");`, and target avx2 in a first block
declaration, then target sse4.2.

## 2. Cause in kiln

- Kiln has one redeclaration chain per entity, and the attribute readers ask "does ANY declaration of the chain have it" (`Ast::any_redecl_has`,
  `inherited_attr`, `is_weak_decl`, `section_of`, `is_noreturn_fn`, `has_fn_attr`, `ctor_dtor_priority`, `vis_of`, ...). Block-scope and friend
  declarations are in that chain. (Reading; the grids fit it: `P-X-D` is wrong and `X-D` mostly right.)
- Why a template body does it at parse time: `find_prev_function` / `find_prev_linkage` (`decl.rs`) link the PATTERN's declaration to a namespace-scope
  declaration while the body is parsed; only a dependent function type is skipped. `note_local_extern` skips templates. Shown by probe: `Tu-D` (no earlier
  `int f();`) is right, `P-Tu-D` is wrong, for every attribute.
- The asm label goes another way: `act_on_asm_label` writes it to the entity's first declaration (`cold.asm_label`) at once, also from a pattern.
  It is not called for friends, so a friend's label is always lost (cells `asm.F-*`).
- A friend naming a specialization: `befriend_spec` (`class/friend.rs`) makes only a Friend node; the written attributes have no declaration to sit on. (Reading.)

## 3. Clang's rule, the same at 22 and 19

It is neither "most recent declaration" nor "any earlier declaration":

1. A declaration takes attributes from ONE older declaration, and through it from that one's older declaration:
   a) a declaration in an enclosing block of the same function; else b) the last namespace-scope one; else c) the FIRST block-scope one.
   A friend counts as (b) only if it had no older declaration itself.
2. So with `int f();` at namespace scope first, nothing written in a block or friend gets to the definition.
3. A declaration in an uninstantiated template is never that older declaration. In an instantiated one it is made at the instantiation: at once for a
   deduced return type, a generic lambda call and an explicit instantiation, else at the end of the unit (after the definition).
4. An attribute after the definition does not count.

Per attribute:

| attributes | rule |
|---|---|
| weak, constructor, destructor, aligned, const, pure, cold, hot, noinline, always_inline, target, optnone, minsize, annotate, returns_twice, convergent, noduplicate, leaf, nomerge, not_tail_called, zero_call_used_regs, no_stack_protector, no_split_stack, no_sanitize, patchable, nouwtable, disable_tail_calls, tls_model, model, ... | 1-4 |
| section, asm label | 1-4, AND from the declaration through which the symbol is first used by a function emitted before the definition (section 4) |
| used, retain on a function | ANY earlier declaration, uninstantiated pattern included (if the function was declared before it). Kiln does this in most cells; it differs in `X-Fp-D` and some instantiated positions |
| used, retain on a variable | only on the definition; ignored on any other declaration. Kiln applies them, also from namespace scope |
| visibility | 1-4 for the definition; an undefined symbol takes the most recent declaration at its first use. Never copied from a pattern to an instantiated declaration (a friend WITH a body still has its pattern's) |
| noreturn | same cells as 1-4 for block, friend and template positions; it does not show as an inherited attribute in clang's dump |
| deprecated, warn_unused_result, unused, error, warning, function_return | inherited by 1-4 in clang's dump; no object difference seen |
| not inherited in the dump | malloc, artificial, gnu_inline, overloadable, enable_if, assume_aligned, sentinel, nocf_check, strictfp, packed |
| abi_tag, ms_abi, preserve_most, regcall, nothrow, no_caller_saved_registers | clang rejects them on a redeclaration after a plain one. Kiln accepts abi_tag there, namespace scope too |
| alias, ifunc | belong to that declaration only. Kiln makes the whole entity an alias |
| weakref | no difference seen |

Check of the rule: written as a program (`model.py`) and compared with clang 22: all 3460 C++ cells and all 819 C cells agree; `used` in C agrees in the 72 cells
that are valid C. That model was corrected against these grids while I wrote it. The independent check is `model2.py`: two different attributed declarations,
1296 valid programs, all right on the first run (324 more were invalid and are left out).

## 4. Cells that depend on a use

`P` = `int f();`, `B` = block with the attributed declaration AND a call, `b` = the same without a call, `U` = a function calling `f` through `P`, `D` = definition.

| cell | section in clang | asm label in clang | kiln |
|---|---|---|---|
| P-B-D | reaches | reaches | reaches |
| P-b-D | no | no | reaches: wrong |
| P-(inline, member or lambda user)-D | no, it is emitted later | no | reaches: wrong |
| P-(explicit instantiation, explicit specialization)-D | reaches | reaches | reaches |
| P-U-B-D | no | error "cannot apply asm label ... after its first use" | section wrong; label the same error |

So these two attributes cannot be settled in Sema: it needs the order in which functions are emitted. Kiln's `Cg::get_fn(d)` and the variable path do get the
declaration the use names (already used for visibility and `code_model_of`), so it can be done there. (Reading.) The label is harder: about 25 places outside
the mangler ask for the name by the first declaration.
Undefined symbols depend on a use too: after a use through a plain declaration, a later `weak` or `hidden` does not count in clang (`P-U-A`, `P-U-B`),
kiln applies it, at namespace scope as well.

## 5. The grids

| grid | programs | kiln's object differs from clang | file |
|---|---|---|---|
| C++, 8 function and 7 variable attributes, 25 positions, 11 orders | 3460 | 1585 | gridcxx.pkl, tab-cxx.txt |
| C, the same without `used` | 819 | 380 | gridc.pkl, tab-c.txt |
| C, `used` | 126 | 2 | gridcu.pkl, tab-c.txt |
| two attributed declarations; undefined entities | 1935 | see multi.pkl | multi.pkl |
| all attributes (IR), 15 orders | 1403 | table in attr.txt | attr.pkl |
| other forms: extern "C", namespaces, qualified friends, friend with body, friend templates, constexpr, default argument, concept | 125 | 84 | forms.txt |

No crash or timeout in any grid. In the C, C++, two-declaration and forms grids no answer depends on the level; in the all-attributes grid 9 cells do
(target_clones and `model`).
- C++: kiln ADDS an attribute in 1445 cells and DROPS one clang carries in 104. In 1249 cells g++ agrees with clang and kiln is alone; in 218 g++ agrees with
  kiln (mostly friends); in 92 there are three answers.
- C: kiln adds in 380. gcc agrees with kiln in 286, with clang in 70, three answers in 24.
- g++ differs from clang in 923 C++ and 425 C cells (6 more for `used` in C). These are what the spec has to list, by rule and not one by one:
  gcc in C merges every declaration; g++ merges friends, not blocks; both take section, weak, constructor after the definition; g++ gives nothing from a block's section.
- The g++ counts are g++ 14's; g++ 16.1 gives the same reach in every cell. g++ 13 gives another object than g++ 14 in 22 C++ cells and 4 programs of the
  other forms (seen there: it ignores `section` on a friend in a class template).
- These counts are cells of my grid, not a measure of how often real code meets them.

Where kiln drops what clang carries (the reverse case for review): an asm label on a friend that is the first declaration, with or without a body; a block
declaration first and then a plain friend (`X-Fp-D`: weak, hidden, constructor, destructor, retain, section, asm for some positions); `extern` variables in an
instantiated template or generic lambda (weak, section); `hidden` on a friend with a body in a class template.

## 6. Friend that names a specialization

Source of the grid: WP-5890's author, `spec-friend/gen.py` and `specgrid.txt`, 60 programs. Not built again. Its result: kiln = g++ 14 and 16.1 in all 60; kiln
differs from clang in 26, the same at 22 and 19, all where `K<int>` is instantiated.

    inline int n = 7;
    template<class U> int probe();
    template<> int probe<int>();                                        // "declared"; the others: implicit, explicit-inst
    template<class T> struct K { friend ATTR int probe<int>(); };       // "written"; "dependent": probe<T>
    int touch(...);
    namespace acme { int touch(const K<int> &); }
    namespace acme { struct E { int v; }; }                             // "legacy" instead: K<int> is not instantiated
    constexpr int x = sizeof(touch(acme::E{}));
    template<> int probe<int>() { n = 50; return 1; }
    int main() { return n; }

| ATTR, K<int> instantiated | declared (written / dependent) | implicit | explicit-inst | kiln, g++ 14, 16.1 |
|---|---|---|---|---|
| constructor | clang: exit 50 / 50 | 50 / 50 | 50 / 50 | 7 in all |
| const | clang: `memory(none)` | same | same | not there |
| section("zork") | clang: in zork | same | same | not there |
| asm label "lab" | clang: symbol `lab` | same | same | `_Z5probeIiEiv` |
| weak | clang: WEAK | no difference, already WEAK | same | GLOBAL when declared |
| K<int> not instantiated, any ATTR | no attribute | same | same | equal |

I reran 10 of the 60 myself at both levels and with g++ 14 and 16.1 (`spf2/out.txt`): constructor, weak, section and label, two "acme" programs each, plus
constructor and label "legacy". All 10 agree with that table. I did not rerun `const`.
Added in the same form, the four attributes it lacks: destructor and retain reach in clang and not in kiln or g++, 6 of 6 each; hidden does not reach in clang
either (visibility is not copied from a pattern), so kiln is right; `used` shows nothing here, because the function is emitted anyway.
Added orders it lacks, 70 programs (`gridsp-orders.pkl`): after the definition, or after an explicit instantiation, the friend changes nothing in clang; after a
use an asm label is an error in clang. An explicit specialization `template<> int probe<int>() __asm__("L");` at namespace scope loses its label in kiln;
clang and g++ keep it. That is a separate fault.

Which side to follow: **clang's, for the level.** (1) The label decides the symbol's name: with g++'s answer a kiln object and a clang object of one program
do not link with each other. The other attributes are in the same object that this package promises to match. (2) It is no special rule in clang: the friend
is a redeclaration of the specialization and section 3 applies. Two rules for friends would be the odd choice, since this package makes a friend
naming a plain function follow clang. (3) That kiln equals g++ here is no choice made in kiln, it loses the attribute.
Against it: overload resolution alone can then make a function run before `main`. That is clang's behaviour; the spec should say so and that g++ differs.

## 7. C and glibc renames

- A C unit with 21 libc headers and `_FILE_OFFSET_BITS=64`: the same 39 undefined symbols from kiln, clang and gcc, at gnu89, gnu17, gnu2x, both levels.
- Block-scope prototypes with `__isoc99_sscanf`, `lseek64`, `open64`, `__xpg_strerror_r`, `__isoc23_strtol`, `ftruncate64`, without and with the headers: the same
  symbols, and the same rejection by clang and kiln of one conflicting label (gnu2x with headers). Usual C code works today and is in form `B` or `P-B-U`, which clang's rule keeps.
- 360 small rename programs (`ren.txt`): 97 differ from clang. Where the function is not a builtin: `P-b-U`, `P-(inline user)-U` (kiln renames, clang does not)
  and a second renaming block (`P-B-B2`: clang rejects). A fix by section 3 and 4 changes these to clang's answer; gcc renames in all of them.
- Separate fault, namespace scope too: `memcpy` and `abs` with an asm label: kiln still expands the builtin, clang calls the label.

## 8. Base for step 2

**WP-5800's head, 13e9e0f6d, with WP-4505 merged in, or main once both have landed.** The two branches merge without conflict (checked, WP-4505 at 5c8eb321c).
- WP-5800 changes the functions this fix has to change: `attr_redecls` and `attr_self_and_prev` (new), `any_redecl_has`, `inherited_attr`, `emission_attr` (new)
  in `ast.rs`; `has_attr` and `vis_of` in `visibility.rs`; `prior_definition` in `after_def.rs`; `finish_visibility_attrs`.
- WP-4505 meets it in `check_section_redecl` (new, walks `prev`, so it would warn against a block declaration clang does not look at) and
  `static_member_def_attrs`. It does not touch `section_of` or `decl_section`.

Proposed fix, a proposal and not tried: one function for "the declaration whose attributes `d` takes" by section 3, used by `attr_redecls` and
`attr_merge_prev`; readers start at the definition; section, label, undefined weak and visibility from the first use in codegen; the friend's attributes put
on the specialization in `instantiate_friend_spec`. If that older declaration has to be STORED, the PCH and module image formats change and I need numbers;
whether it can be derived from the chain is open. WP-5890's bit stays as it is.

## 9. Faults outside this package (found on the way)

asm label after the definition renames in kiln only; `hidden` on a variable after its definition; `target_clones` on a namespace-scope declaration before the definition: kiln at 22 rejects the call as
ambiguous as clang 19 does, clang 22 accepts it;
abi_tag on a redeclaration accepted; `no_sanitize` on an `extern` variable in a block rejected; `internal_linkage` from a block: linkage right, name `_Z1fv` for `_ZL1fv`;
the builtin labels (7); the label of an explicit specialization (6). `friend int Q<int>::f();` followed by `template struct Q<int>;`: clang 22 and 19 emit no
`Q<int>::f`, kiln and g++ do, also without any attribute.

## 10. Not run

Text against PCH, module and image; the emitted-definitions query against the object; aarch64; corpus and header IR; `[[...]]` spellings; `flatten`, `nodebug`,
`no_instrument_function`, `xray` have no visible effect in my programs, so kiln is not shown right for them (clang's dump says rule 1-4); Windows and macOS.
No throwaway change was built: the causes marked as readings are not proved by one.

## Appendix A. C++ tables
Positions: A namespace scope; B block with use; b block without; Bi inline user; N nested block; BP attributed, then plain inside; PB plain, then attributed inside;
M member function; La lambda; Gu/Gi generic lambda not called/called; Tu/Ti/Ta/Tx/Ts/Td function template never instantiated/implicitly/with deduced return type/
explicitly instantiated/explicit specialization/discarded branch; Mu/Mi/Mx member of a class template; F/Fu/Fi/Fx/Fl friend of a class/of a class template never
instantiated/implicit/explicit/of a local class. Orders: X the position, P `int f();`, D definition, U use, C plain block with use, Fp plain friend.
Generator: `gen.py`.
    
    cxx fn asm   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..   ....   ....   ....   ....   ....  
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..   .+..*  ....   .+..*  .+..*  ....  
    P-D-X      +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  +...*  +...*  +...*  +...*  ....   ....   ....   ....   ....  
    P-X-P-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..   ....   ....   ....   ....   ....  
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..   .+..*  ....   .+..*  .+..*  ....  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..   .+..*  ....   .+..*  .+..*  ....  
    C-X-D      RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR..   RR..   RR..   RR..   RR..   RR..   RR++   RR..   RR..   RR..   RR..   .R..*  .R..*  .R..*  .R..*  .R..* 
    P-U-X-D    RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR..   RR..   RR..   RR..   RR..   RR..   RR++   RR..   RR..   RR..   RR..   .R..*  .R..*  .R..*  .R..*  .R..* 
    P-X-U-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..   ....   ....   ....   ....   ....  
    P-X-Fp-D   ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..   ....   ....   ....   ....   ....  
    X-Fp-D     ++++   ++++*  .+++*  ++++*  ++++*  ++++*  +.++*  .+++*  .+++*  ....   ++..*  ....   +...*  ++..*  ++..*  ++++*  ....   ....   +...*  ++..*  .+..*  ....   .+..*  .+..*  ....  
    
    cxx fn section   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   ++..   +...*  +...*  ++..   ++..   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++..   ++..   +...*  +...*  +...*  ++..   +.++*  ....   +.++*  +.++*  +...* 
    X-D        ++++   ++..   ++..   ++..   ++..   ++..   +...*  ++..   ++..   ....   ++..   ....   +...*  ++..   ++..   ++..   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ..++   ....   +.++*  +.++*  ....  
    P-X-P-D    ++++   ++..   +...*  +...*  ++..   ++..   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++..   ++..   +...*  +...*  +...*  ++..   +.++*  ....   +.++*  +.++*  +...* 
    X-P-D      ++++   ++..   ++..   ++..   ++..   ++..   +...*  ++..   ++..   ....   ++..   ....   +...*  ++..   ++..   ++..   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    X-C-D      ++++   ++..   ++..   ++..   ++..   ++..   +...*  ++..   ++..   ....   ++..   ....   +...*  ++..   ++..   ++..   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ..++   ....   ..++   ..++   +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-U-D    ++++   ++..   +...*  +...*  ++..   ++..   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++..   ++..   +...*  +...*  +...*  ++..   +.++*  ....   +.++*  +.++*  +...* 
    P-X-Fp-D   ++++   ++..   +...*  +...*  ++..   ++..   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++..   ++..   +...*  +...*  +...*  ++..   +.++*  ....   +.++*  +.++*  +...* 
    X-Fp-D     ++++   ++..   .+..*  .+..*  ++..   ++..   +...*  .+..*  .+..*  ....   .+..*  ....   +...*  .+..*  ++..   ++..   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    
    cxx fn weak   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ..++   ....   +.++*  +.++*  ....  
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..   ++++   ....   ++++   ++++   +...* 
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-Fp-D   ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-Fp-D     ++++   .+++*  .+++*  .+++*  .+++*  .+++*  ....   .+++*  .+++*  ....   .+..*  ....   +...*  .+..*  .+..*  .+++*  ....   ....   +...*  .+..*  ++++   ....   ++++   ++++   +...* 
    
    cxx fn hidden   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   ....   ....   +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ..++   ..++   ..++   ..++   ..++   ++++   ..++   ..++   ..++   ..++   ++++   ....   +...*  +...*  +...* 
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   +.++*  ....   ....   ....   +...* 
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   ....   ....   +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ..++   ..++   ..++   ..++   ..++   ++++   ..++   ..++   ..++   ..++   ++++   ....   +...*  +...*  +...* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ..++   ..++   ..++   ..++   ..++   ++++   ..++   ..++   ..++   ..++   ++++   ....   +...*  +...*  +...* 
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +...*  +...*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   ....   ....   +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   ....   ....   +...* 
    P-X-Fp-D   ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   ....   ....   +...* 
    X-Fp-D     ++++   .+++*  .+++*  .+++*  .+++*  .+++*  ....   .+++*  .+++*  ..++   ..++   ..++   ..++   ..++   ..++   .+++*  ..++   ..++   ..++   ..++   ++++   ....   +...*  +...*  +...* 
    
    cxx fn ctor   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   +...* 
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ..++   ....   +.++*  +.++*  ....  
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   +...* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   +...* 
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-Fp-D   ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-Fp-D     ++++   .+++*  .+++*  .+++*  .+++*  .+++*  ....   .+++*  .+++*  ..++   .+++*  ..++   +.++*  .+++*  .+++*  .+++*  ..++   ..++   +.++*  .+++*  ++++   ....   ++++   ++++   +...* 
    
    cxx fn dtor   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   +...* 
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ++++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ..++   ....   +.++*  +.++*  ....  
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   +...* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   +...* 
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    P-X-Fp-D   ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ++++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  ....   +.++*  +.++*  +...* 
    X-Fp-D     ++++   .+++*  .+++*  .+++*  .+++*  .+++*  ....   .+++*  .+++*  ..++   ++++*  ..++   +.++*  .+++*  .+++*  .+++*  ..++   ..++   +.++*  .+++*  ++++   ....   ++++   ++++   +...* 
    
    cxx fn used   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   ++++   ++..   ++++   ++++   ++++   ++++   ++..   ++..   ++..   ++++   ++..   ++++   ++++   ++++   ++++   ++..   ++..   ++++   ++++   ++++   ....   ++..   ++..   ++..  
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ..++   ++++   ..++   ++++   ++++   ++++   ++++   ..++   ..++   ++++   ++++   ++++   ....   ++..   ++..   ++..  
    P-D-X      ..++   ++++   ....   ++++   ++++   ++++   ++++   ....   ....   ....   ++++   ....   ++++   ++++   ++++   ++++   ....   ....   ++++   ++++   ..++   ....   +...*  +...*  ....  
    P-X-P-D    ++++   ++++   ++..   ++++   ++++   ++++   ++++   ++..   ++..   ++..   ++++   ++..   ++++   ++++   ++++   ++++   ++..   ++..   ++++   ++++   ++++   ....   ++..   ++..   ++..  
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ..++   ++++   ..++   ++++   ++++   ++++   ++++   ..++   ..++   ++++   ++++   ++++   ....   ++..   ++..   ++..  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    C-X-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-U-X-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-U-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-Fp-D   ++++   ++++   ++..   ++++   ++++   ++++   ++++   ++..   ++..   ++..   ++++   ++..   ++++   ++++   ++++   ++++   ++..   ++..   ++++   ++++   ++++   ....   ++..   ++..   ++..  
    X-Fp-D     ++++   ++++*  .+++*  ++++*  ++++*  ++++*  ++++*  .+++*  .+++*  ..++   ++++*  ..++   ++++   ++++*  ++++*  ++++*  ..++   ..++   ++++   ++++*  ++++   ....   ++..   ++..   ++..  
    
    cxx fn retain   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx     F      Fu     Fi     Fx     Fl    
    P-X-D      ++++   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++++   ....   ++++   ++++   ++..  
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   ++..   ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   ++..  
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ..++   ....   +.++*  +.++*  ....  
    P-X-P-D    ++++   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++++   ....   ++++   ++++   ++..  
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   ++..   ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   ++..  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   ++..   ++++   ++++   ..++   ++++   ..++   +.++*  ++++   ++++   ++++   ..++   ..++   +.++*  ++++   ++++   ....   ++++   ++++   ++..  
    C-X-D      ++++   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++++   ....   ++++   ++++   ++..  
    P-U-X-D    ++++   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++++   ....   ++++   ++++   ++..  
    P-X-U-D    ++++   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++++   ....   ++++   ++++   ++..  
    P-X-Fp-D   ++++   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++..   ++++   ....   ++++   ++++   ++..  
    X-Fp-D     ++++   .+++*  .+++*  .+++*  .+++*  .+++*  .+..*  .+++*  .+++*  ..++   .+++*  ..++   +.++*  .+++*  .+++*  .+++*  ..++   ..++   +.++*  .+++*  ++++   ....   ++++   ++++   ++..  
    
    cxx var asm   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..  
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..  
    P-D-X      +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  +...*  +.++*  +...*  +...*  +...*  +...* 
    P-X-P-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..  
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++*  ++++   ++++   ....   ++..   ....   +...*  ++..   ++..   ++++   ....   ....   +...*  ++..  
    C-X-D      RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR..   RR..   RR..   RR..   RR..   RR..   RR++   RR..   RR..   RR..   RR..  
    P-U-X-D    RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR++   RR..   RR..   RR..   RR..   RR..   RR..   RR++   RR..   RR..   RR..   RR..  
    P-X-U-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++*  +.++*  +.++*  +...*  +...*  +...*  +...*  +...*  ++..   ++++   +...*  +...*  +...*  ++..  
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
    cxx var section   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      ++++   ++RR   +.RR*  +.RR*  ++RR   ++RR   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  ++RR   ++RR   +.RR*  +.RR*  +.RR*  ++RR  
    X-D        ++++   ++RR   ++RR   ++RR   ++RR   ++RR   +.RR*  ++RR   ++RR   ..RR   .+RR*  ..RR   ..RR   .+RR*  .+RR*  ++RR   ..RR   ..RR   ..RR   .+RR* 
    P-D-X      ..++   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR  
    P-X-P-D    ++++   ++RR   +.RR*  +.RR*  ++RR   ++RR   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  ++RR   ++RR   +.RR*  +.RR*  +.RR*  ++RR  
    X-P-D      ++++   ++RR   ++RR   ++RR   ++RR   ++RR   +.RR*  ++RR   ++RR   ..RR   .+RR*  ..RR   ..RR   .+RR*  .+RR*  ++RR   ..RR   ..RR   ..RR   .+RR* 
    X-C-D      ++++   ++RR   ++RR   ++RR   ++RR   ++RR   +.RR*  ++RR   ++RR   ..RR   .+RR*  ..RR   ..RR   .+RR*  .+RR*  ++RR   ..RR   ..RR   ..RR   .+RR* 
    C-X-D      ++++   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR* 
    P-U-X-D    ++++   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR* 
    P-X-U-D    ++++   ++RR   +.RR*  +.RR*  ++RR   ++RR   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  ++RR   ++RR   +.RR*  +.RR*  +.RR*  ++RR  
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
    cxx var weak   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ....   .+..*  ....   ....   .+..*  .+..*  ++++   ....   ....   ....   .+..* 
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....  
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ....   .+..*  ....   ....   .+..*  .+..*  ++++   ....   ....   ....   .+..* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ....   .+..*  ....   ....   .+..*  .+..*  ++++   ....   ....   ....   .+..* 
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
    cxx var hidden   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ..++   ..++   ..++   ..++   ..++   ++++   ..++   ..++   ..++   ..++  
    P-D-X      +.++*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ..++   ..++   ..++   ..++   ..++   ++++   ..++   ..++   ..++   ..++  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ..++   ..++   ..++   ..++   ..++   ++++   ..++   ..++   ..++   ..++  
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
    cxx var used   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      +...*  ++++   +...*  ++++   ++++   ++++   ++++   +...*  +...*  +...*  ++++   +...*  ++++   ++++   ++++   ++++   +...*  +...*  ++++   ++++  
    X-D        +...*  ++++   +...*  ++++   ++++   ++++   ++++   +...*  +...*  ....   ++++   ....   ++++   ++++   ++++   ++++   ....   ....   ++++   ++++  
    P-D-X      ..++   ++++   ....   ++++   ++++   ++++   ++++   ....   ....   ....   ++++   ....   ++++   ++++   ++++   ++++   ....   ....   ++++   ++++  
    P-X-P-D    +...*  ++++   +...*  ++++   ++++   ++++   ++++   +...*  +...*  +...*  ++++   +...*  ++++   ++++   ++++   ++++   +...*  +...*  ++++   ++++  
    X-P-D      +...*  ++++   +...*  ++++   ++++   ++++   ++++   +...*  +...*  ....   ++++   ....   ++++   ++++   ++++   ++++   ....   ....   ++++   ++++  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    C-X-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-U-X-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-U-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
    cxx var retain   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-D        +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ....   ....   ....   ....   ....   ....   +...*  ....   ....   ....   ....  
    P-D-X      ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....  
    P-X-P-D    +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-P-D      +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ....   ....   ....   ....   ....   ....   +...*  ....   ....   ....   ....  
    X-C-D      +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  ....   ....   ....   ....   ....   ....   +...*  ....   ....   ....   ....  
    C-X-D      +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-U-X-D    +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-U-D    +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
    cxx var aligned   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB     M      La     Gu     Gi     Tu     Ti     Ta     Tx     Ts     Td     Mu     Mi     Mx    
    P-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   ..++   ++++   ++++   ++++   ..++   ..++   ..++   ++++  
    P-D-X      ..++   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....   ....  
    P-X-P-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   ..++   ++++   ++++   ++++   ..++   ..++   ..++   ++++  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +...*  ++++   ++++   ..++   ++++   ..++   ..++   ++++   ++++   ++++   ..++   ..++   ..++   ++++  
    C-X-D      ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-U-X-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-U-D    ++++   +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-Fp-D     -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -      -   
    
## Appendix B. C tables
    
    c fn asm   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-P-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      RR++   RR++   RR++   RR++   RR++   RR++   RR++  
    P-U-X-D    RR++   RR++   RR++   RR++   RR++   RR++   RR++  
    P-X-U-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn section   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn weak   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn hidden   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn ctor   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn dtor   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn retain   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    C-X-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-U-X-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-U-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var asm   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-P-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      RR++   RR++   RR++   RR++   RR++   RR++   RR++  
    P-U-X-D    RR++   RR++   RR++   RR++   RR++   RR++   RR++  
    P-X-U-D    ++++   ++++   +.++*  +.++*  ++++   ++++   +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var section   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++RR   +.RR*  +.RR*  ++RR   ++RR   +.RR* 
    X-D        ++++   ++RR   ++RR   ++RR   ++RR   ++RR   +.RR* 
    P-D-X      ..++   ..RR   ..RR   ..RR   ..RR   ..RR   ..RR  
    P-X-P-D    ++++   ++RR   +.RR*  +.RR*  ++RR   ++RR   +.RR* 
    X-P-D      ++++   ++RR   ++RR   ++RR   ++RR   ++RR   +.RR* 
    X-C-D      ++++   ++RR   ++RR   ++RR   ++RR   ++RR   +.RR* 
    C-X-D      ++++   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR* 
    P-U-X-D    ++++   +.RR*  +.RR*  +.RR*  +.RR*  +.RR*  +.RR* 
    P-X-U-D    ++++   ++RR   +.RR*  +.RR*  ++RR   ++RR   +.RR* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var weak   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var hidden   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      +.++*  +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var retain   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-D        +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-D-X      ....   ....   ....   ....   ....   ....   ....  
    P-X-P-D    +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-P-D      +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    X-C-D      +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    C-X-D      +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-U-X-D    +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-U-D    +...*  +...*  +...*  +...*  +...*  +...*  +...* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var aligned   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-D        ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    P-D-X      ..++   ..++   ..++   ..++   ..++   ..++   ..++  
    P-X-P-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    X-P-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    X-C-D      ++++   ++++   ++++   ++++   ++++   ++++   +.++* 
    C-X-D      ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-U-X-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-U-D    ++++   +.++*  +.++*  +.++*  +.++*  +.++*  +.++* 
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c fn used   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    X-D        ++++   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    P-D-X      ..++   ++++   ..++   ++++   ++++   ++++   ++++  
    P-X-P-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    X-P-D      ++++   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    X-C-D      ++++   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    C-X-D      RRRR   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    P-U-X-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-U-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
    c var used   cell = kiln22 clang22 g++14 g++16 (+ reaches, . not, R rejected, * kiln differs)
               A      B      b      Bi     N      BP     PB    
    P-X-D      ++++   ++++   +.++*  ++++   ++++   ++++   ++++  
    X-D        ++++   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    P-D-X      ..++   ++++   ..++   ++++   ++++   ++++   ++++  
    P-X-P-D    ++++   ++++   +.++*  ++++   ++++   ++++   ++++  
    X-P-D      ++++   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    X-C-D      ++++   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    C-X-D      RRRR   RRRR   RRRR   RRRR   RRRR   RRRR   RRRR  
    P-U-X-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-U-D    ++++   ++++   ++++   ++++   ++++   ++++   ++++  
    P-X-Fp-D     -      -      -      -      -      -      -   
    X-Fp-D       -      -      -      -      -      -      -   
    
## Appendix C. All attributes (IR against clang 22; = equal, * differs, kR only kiln rejects, cR only clang rejects), and what the definition inherits in the dump
    crash [] 0
    cells whose equality differs between 22 and 19: 9
    kiln against clang 22 IR   P-A-D   A-D     P-b-D   b-D     P-B-D   B-D     P-Tu-D  P-Ta-D  P-F-D   F-D     P-D-b   P-A     P-B     B       P-D    
    fn noreturn                =       =       *       =       *       =       *       *       *       =       *       =       *       =       =      
    fn const                   =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn pure                    =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn cold                    =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn hot                     =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn noinline                =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn always_inline           =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn unavailable             =       =       kR      =       =       =       =       =       kR      =       =       =       =       =       =      
    fn leaf                    =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn target                  =       =       *       =       *       =       *       *       *       =       *       =       =       =       =      
    fn target_clones           kR      kR      =       *       =       kR      kR      =       =       *       *       =       =       =       =      
    fn minsize                 =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn optnone                 =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn no_profile              =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn disable_tail_calls      =       =       *       =       =       =       *       *       *       =       =       =       =       =       =      
    fn convergent              =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn noduplicate             =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn annotate                =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn returns_twice           =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn abi_tag                 cR      =       cR      =       cR      =       cR      cR      cR      =       =       cR      cR      =       =      
    fn internal_linkage        =       =       =       *       =       *       =       =       =       =       =       =       =       *       =      
    fn aligned                 =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn patchable               =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn slh                     =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn alias                   =       =       =       =       =       =       =       =       =       =       =       =       *       =       =      
    fn ifunc                   =       =       =       =       =       =       =       =       =       =       =       =       *       =       =      
    fn weak                    =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn section                 =       =       *       =       =       =       *       *       *       =       =       =       =       =       =      
    fn hidden                  =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn ctor                    =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn dtor                    =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    fn not_tail_called         =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn zero_regs               =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn naked                   =       =       kR      =       kR      =       kR      kR      kR      =       =       =       =       =       =      
    fn enable_if               *       =       =       =       *       =       =       =       =       =       =       *       *       =       =      
    fn nomerge                 =       =       *       =       *       =       *       *       *       =       =       =       *       =       =      
    fn nouwtable               =       =       *       =       *       =       *       *       *       =       =       =       =       =       =      
    var aligned                =       =       *       =       *       =       *       *       -       -       =       =       =       =       =      
    var tls_model              =       =       *       =       *       *       *       *       -       -       =       =       =       =       =      
    var model                  =       =       *       =       =       =       *       *       -       -       =       =       =       =       =      
    var alias                  =       =       =       =       =       =       =       =       -       -       =       =       *       =       =      
    var section                =       =       *       =       =       =       *       *       -       -       =       =       =       =       =      
    var used                   *       *       *       *       *       *       *       *       -       -       =       =       =       =       =      
    var retain                 *       *       *       *       *       *       *       *       -       -       =       =       =       =       =      
    var internal_linkage       =       =       =       *       =       *       =       =       -       -       =       =       =       *       =      
    var no_sanitize            =       =       kR      kR      kR      kR      kR      kR      -       -       kR      =       kR      kR      =      
    var annotate               =       =       *       =       *       =       *       *       -       -       =       =       =       =       =      
    var weak                   =       =       *       =       *       =       *       *       -       -       =       =       =       =       =      
    var hidden                 =       =       *       =       *       =       *       *       -       -       *       =       =       =       =      
    var abi_tag                cR      =       cR      =       cR      =       cR      cR      -       -       =       cR      cR      =       =      
    equal everywhere: fn.nothrow fn.malloc fn.flatten fn.no_instrument_function fn.warn_unused_result fn.deprecated fn.error fn.warning fn.artificial fn.gnu_inline fn.no_split_stack fn.no_stack_protector fn.nodebug fn.no_sanitize fn.ms_abi fn.preserve_most fn.regcall fn.no_caller_saved fn.xray fn.weakref fn.used fn.retain fn.fnret fn.nocf fn.overloadable fn.diagnose_if fn.code_align fn.unused fn.weak_import fn.nobuiltin fn.strictfp fn.cleanup fn.sentinel fn.callback var.common var.nocommon var.nodebug var.no_destroy var.init_priority var.const_init var.selectany var.mode var.unused var.deprecated var.weakref var.weak_import var.packed
    
    clang ast: attributes of the LAST declaration (definition)
    fn noreturn                . . . . . . . . .
    fn nothrow                 R . R . R . R R .
    fn const                   + + . + . + . . +
    fn pure                    + + . + . + . . +
    fn malloc                  . . . . . . . . .
    fn cold                    + + . + . + . . +
    fn hot                     + + . + . + . . +
    fn noinline                + + . + . + . . +
    fn always_inline           + + . + . + . . +
    fn flatten                 + + . + . + . . +
    fn no_instrument_function  + + . + . + . . +
    fn warn_unused_result      + + . + . + . . +
    fn deprecated              + + . + . + . . +
    fn unavailable             R R . R R R R . R
    fn error                   R + R + R + R R +
    fn warning                 R + R + R + R R +
    fn leaf                    + + . + . + . . +
    fn artificial              . . . . . . . . .
    fn gnu_inline              . . . . . . . . .
    fn no_split_stack          + + . + . + . . +
    fn no_stack_protector      + + . + . + . . +
    fn target                  + + . + . + . . +
    fn target_clones           + + R + R + . R +
    fn minsize                 + + . + . + . . +
    fn optnone                 + + . + . + . . +
    fn nodebug                 + + . + . + . . +
    fn no_sanitize             + + . + . + . . +
    fn no_profile              + + . + . + . . +
    fn disable_tail_calls      + + . + . + . . +
    fn convergent              + + . + . + . . +
    fn noduplicate             + + . + . + . . +
    fn annotate                + + . + . + . . +
    fn returns_twice           + + . + . + . . +
    fn abi_tag                 R . R . R . R R .
    fn internal_linkage        R + R + R + R R +
    fn ms_abi                  R . R . R . R R .
    fn preserve_most           R . R . R . R R .
    fn regcall                 R . R . R . R R .
    fn no_caller_saved         R + R + R + R R +
    fn aligned                 + + . + . + . . +
    fn patchable               + + . + . + . . +
    fn xray                    + + . + . + . . +
    fn slh                     + + . + . + . . +
    fn alias                   R R R R R R R R R
    fn ifunc                   R R R R R R R R R
    fn weakref                 R R R R R R R R R
    fn weak                    + + . + . + . . +
    fn used                    + + + + + + + + +
    fn retain                  + + + + + + + + +
    fn section                 + + . + . + . . +
    fn hidden                  + + . + . + . . +
    fn ctor                    + + . + . + . . +
    fn dtor                    + + . + . + . . +
    fn not_tail_called         + + . + . + . . +
    fn zero_regs               + + . + . + . . +
    fn fnret                   + + . + . + . . +
    fn nocf                    . . . . . . . . .
    fn naked                   R R . R . R . . R
    fn overloadable            . . . . . . . . .
    fn enable_if               . . . . . . . . .
    fn diagnose_if             + + . + . + . . +
    fn nomerge                 + + . + . + . . +
    fn code_align              . . . . . . . . .
    fn unused                  + + . + . + . . +
    fn weak_import             + + . + . + . . +
    fn nouwtable               + + . + . + . . +
    fn nobuiltin               R R R R R R R R R
    fn strictfp                . . . . . . . . .
    fn cleanup                 + + . + . + . . +
    fn sentinel                . . . . . . . . .
    fn callback                R R R R R R R R R
    var aligned                + + . + . + . - -
    var tls_model              + + . + . + . - -
    var common                 R R R R R R R - -
    var nocommon               + + . + . + . - -
    var nodebug                + + . + . + . - -
    var no_destroy             + + . + . + . - -
    var init_priority          R R R R R R R - -
    var const_init             + + . + . + . - -
    var selectany              R R R R R R R - -
    var mode                   R R R R R R R - -
    var model                  + + . + . + . - -
    var alias                  R R R R R R R - -
    var section                + + . + . + . - -
    var used                   . . . . . . . - -
    var retain                 . . . . . . . - -
    var unused                 + + . + . + . - -
    var deprecated             + + . + . + . - -
    var internal_linkage       R + R + R + R - -
    var no_sanitize            + + . + . + . - -
    var annotate               + + . + . + . - -
    var weak                   + + . + . + . - -
    var hidden                 + + . + . + . - -
    var weakref                R R R R R R R - -
    var abi_tag                R . R . R . R - -
    var weak_import            + + . + . + . - -
    var packed                 . . . . . . . - -
    
## Appendix D. Other forms
    DIFF externC-block.weak                 kiln=f:W/.text | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block.section              kiln=f:G/S | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block.hidden               kiln=f:G/HID/.text | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block.ctor                 kiln=f:G/.text CTOR | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block.asm                  kiln=L:G/.text | clang=f:G/.text | g++14=L:G/.text
    DIFF externC-block-in-linkage.weak      kiln=f:W/.text | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block-in-linkage.section   kiln=f:G/S | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block-in-linkage.hidden    kiln=f:G/HID/.text | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block-in-linkage.ctor      kiln=f:G/.text CTOR | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-block-in-linkage.asm       kiln=L:G/.text | clang=f:G/.text | g++14=L:G/.text
         externC-block-first.weak           kiln=f:W/.text | clang=f:W/.text | g++14=f:W/.text
         externC-block-first.section        kiln=f:G/S | clang=f:G/S | g++14=f:G/.text
         externC-block-first.hidden         kiln=f:G/HID/.text | clang=f:G/HID/.text | g++14=f:G/HID/.text
         externC-block-first.ctor           kiln=f:G/.text CTOR | clang=f:G/.text CTOR | g++14=f:G/.text
         externC-block-first.asm            kiln=L:G/.text | clang=L:G/.text | g++14=L:G/.text
    DIFF externC-two-ns.weak                kiln=f:W/.text | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-two-ns.section             kiln=f:G/S | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-two-ns.hidden              kiln=f:G/HID/.text | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-two-ns.ctor                kiln=f:G/.text CTOR | clang=f:G/.text | g++14=f:G/.text
    DIFF externC-two-ns.asm                 kiln=L:G/.text | clang=f:G/.text | g++14=f:G/.text
         externC-two-ns-decl.weak           kiln=f:W/.text | clang=f:W/.text | g++14=f:G/.text
         externC-two-ns-decl.section        kiln=f:G/S | clang=f:G/S | g++14=f:G/.text
         externC-two-ns-decl.hidden         kiln=f:G/HID/.text | clang=f:G/HID/.text | g++14=f:G/.text
         externC-two-ns-decl.ctor           kiln=f:G/.text CTOR | clang=f:G/.text CTOR | g++14=f:G/.text
         externC-two-ns-decl.asm            kiln=L:G/.text | clang=L:G/.text | g++14=L:G/.text
    DIFF ns-block.weak                      kiln=_ZN1N1fEv:W/.text | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/.text
    DIFF ns-block.section                   kiln=_ZN1N1fEv:G/S | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/.text
    DIFF ns-block.hidden                    kiln=_ZN1N1fEv:G/HID/.text | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/.text
    DIFF ns-block.ctor                      kiln=_ZN1N1fEv:G/.text CTOR | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/.text
    DIFF ns-block.asm                       kiln=L:G/.text | clang=_ZN1N1fEv:G/.text | g++14=L:G/.text
    DIFF inline-ns-block.weak               kiln=_ZN1N1V1fEv:W/.text | clang=_ZN1N1V1fEv:G/.text | g++14=_ZN1N1V1fEv:G/.text
    DIFF inline-ns-block.section            kiln=_ZN1N1V1fEv:G/S | clang=_ZN1N1V1fEv:G/.text | g++14=_ZN1N1V1fEv:G/.text
    DIFF inline-ns-block.hidden             kiln=_ZN1N1V1fEv:G/HID/.text | clang=_ZN1N1V1fEv:G/.text | g++14=_ZN1N1V1fEv:G/.text
    DIFF inline-ns-block.ctor               kiln=_ZN1N1V1fEv:G/.text CTOR | clang=_ZN1N1V1fEv:G/.text | g++14=_ZN1N1V1fEv:G/.text
    DIFF inline-ns-block.asm                kiln=L:G/.text | clang=_ZN1N1V1fEv:G/.text | g++14=_ZN1N1V1fEv:G/.text
    DIFF friend-qualified-ns.weak           kiln=_ZN1N1fEv:W/.text | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:W/.text
    DIFF friend-qualified-ns.section        kiln=_ZN1N1fEv:G/S | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/S
    DIFF friend-qualified-ns.hidden         kiln=_ZN1N1fEv:G/HID/.text | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/HID/.text
    DIFF friend-qualified-ns.ctor           kiln=_ZN1N1fEv:G/.text CTOR | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/.text
         friend-qualified-ns.asm            kiln=_ZN1N1fEv:G/.text | clang=_ZN1N1fEv:G/.text | g++14=_ZN1N1fEv:G/.text
    DIFF friend-qualified-global.weak       kiln=_Z1fv:W/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:W/.text
    DIFF friend-qualified-global.section    kiln=_Z1fv:G/S | clang=_Z1fv:G/.text | g++14=_Z1fv:G/S
    DIFF friend-qualified-global.hidden     kiln=_Z1fv:G/HID/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/HID/.text
    DIFF friend-qualified-global.ctor       kiln=_Z1fv:G/.text CTOR | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
         friend-qualified-global.asm        kiln=_Z1fv:G/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF friend-member.weak                 kiln=_ZN1Q1fEv:W/.text | clang=_ZN1Q1fEv:G/.text | g++14=_ZN1Q1fEv:G/.text
    DIFF friend-member.section              kiln=_ZN1Q1fEv:G/S | clang=_ZN1Q1fEv:G/.text | g++14=_ZN1Q1fEv:G/.text
    DIFF friend-member.hidden               kiln=_ZN1Q1fEv:G/HID/.text | clang=_ZN1Q1fEv:G/.text | g++14=_ZN1Q1fEv:G/.text
    DIFF friend-member.ctor                 kiln=_ZN1Q1fEv:G/.text CTOR | clang=_ZN1Q1fEv:G/.text | g++14=_ZN1Q1fEv:G/.text
         friend-member.asm                  kiln=_ZN1Q1fEv:G/.text | clang=_ZN1Q1fEv:G/.text | g++14=_ZN1Q1fEv:G/.text
    DIFF friend-member-spec.weak            kiln=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text | clang= | g++14=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text
    DIFF friend-member-spec.section         kiln=_ZN1QIiE1fEv:W/S | clang= | g++14=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text
    DIFF friend-member-spec.hidden          kiln=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/HID/.text | clang= | g++14=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text
    DIFF friend-member-spec.ctor            kiln=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text CTOR | clang= | g++14=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text
    DIFF friend-member-spec.asm             kiln=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text | clang= | g++14=.text._ZN1QIiE1fEv:L/.text _ZN1QIiE1fEv:W/.text
         friend-with-body.weak              kiln=.text._Z1fv:L/.text _Z1fv:W/.text | clang=.text._Z1fv:L/.text _Z1fv:W/.text | g++14=.text._Z1fv:L/.text _Z1fv:W/.text
         friend-with-body.section           kiln=_Z1fv:W/S | clang=_Z1fv:W/S | g++14=_Z1fv:W/S
         friend-with-body.hidden            kiln=.text._Z1fv:L/.text _Z1fv:W/HID/.text | clang=.text._Z1fv:L/.text _Z1fv:W/HID/.text | g++14=.text._Z1fv:L/.text _Z1fv:W/HID/.text
         friend-with-body.ctor              kiln=.text._Z1fv:L/.text _Z1fv:W/.text CTOR | clang=.text._Z1fv:L/.text _Z1fv:W/.text CTOR | g++14=.text._Z1fv:L/.text _Z1fv:W/.text
    DIFF friend-with-body.asm               kiln=.text._Z1fv:L/.text _Z1fv:W/.text | clang=L:W/.text | g++14=.text._Z1fv:L/.text _Z1fv:W/.text
         friend-with-body-T.weak            kiln=.text._Z1fv:L/.text _Z1fv:W/.text | clang=.text._Z1fv:L/.text _Z1fv:W/.text | g++14=.text._Z1fv:L/.text _Z1fv:W/.text
         friend-with-body-T.section         kiln=_Z1fv:W/S | clang=_Z1fv:W/S | g++14=_Z1fv:W/S !! g13 .text._Z1fv:L/.text _Z1fv:W/.text g16 _Z1fv:W/S
    DIFF friend-with-body-T.hidden          kiln=.text._Z1fv:L/.text _Z1fv:W/.text | clang=.text._Z1fv:L/.text _Z1fv:W/HID/.text | g++14=.text._Z1fv:L/.text _Z1fv:W/HID/.text
         friend-with-body-T.ctor            kiln=.text._Z1fv:L/.text _Z1fv:W/.text CTOR | clang=.text._Z1fv:L/.text _Z1fv:W/.text CTOR | g++14=.text._Z1fv:L/.text _Z1fv:W/.text
         friend-with-body-T.asm             kiln=.text._Z1fv:L/.text _Z1fv:W/.text | clang=.text._Z1fv:L/.text _Z1fv:W/.text | g++14=.text._Z1fv:L/.text _Z1fv:W/.text
         friend-template.weak               kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-template.section            kiln=_Z1fIiEiT_:W/S | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-template.hidden             kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/HID/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-template.ctor               kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text CTOR | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
         friend-template.asm                kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
         friend-template-first.weak         kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
         friend-template-first.section      kiln=_Z1fIiEiT_:W/S | clang=_Z1fIiEiT_:W/S | g++14=_Z1fIiEiT_:W/S !! g13 .text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text g16 _Z1fIiEiT_:W/S
         friend-template-first.hidden       kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/HID/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/HID/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/HID/.text
         friend-template-first.ctor         kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text CTOR | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text CTOR | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-template-first.asm          kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=L:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
         friend-template-T.weak             kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-template-T.section          kiln=_Z1fIiEiT_:W/S | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
         friend-template-T.hidden           kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-template-T.ctor             kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text CTOR | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
         friend-template-T.asm              kiln=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | clang=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text | g++14=.text._Z1fIiEiT_:L/.text _Z1fIiEiT_:W/.text
    DIFF friend-dependent.weak              kiln=_Z1fi:W/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:W/.text
    DIFF friend-dependent.section           kiln=_Z1fi:G/S | clang=_Z1fi:G/.text | g++14=_Z1fi:G/S !! g13 _Z1fi:G/.text g16 _Z1fi:G/S
         friend-dependent.hidden            kiln=_Z1fi:G/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
    DIFF friend-dependent.ctor              kiln=_Z1fi:G/.text CTOR | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
         friend-dependent.asm               kiln=_Z1fi:G/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
         friend-dependent-first.weak        kiln=_Z1fi:W/.text | clang=_Z1fi:W/.text | g++14=_Z1fi:W/.text
         friend-dependent-first.section     kiln=_Z1fi:G/S | clang=_Z1fi:G/S | g++14=_Z1fi:G/S !! g13 _Z1fi:G/.text g16 _Z1fi:G/S
    DIFF friend-dependent-first.hidden      kiln=_Z1fi:G/HID/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
         friend-dependent-first.ctor        kiln=_Z1fi:G/.text CTOR | clang=_Z1fi:G/.text CTOR | g++14=_Z1fi:G/.text
    DIFF friend-dependent-first.asm         kiln=_Z1fi:G/.text | clang=L:G/.text | g++14=_Z1fi:G/.text
    DIFF block-dependent.weak               kiln=_Z1fi:W/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
    DIFF block-dependent.section            kiln=_Z1fi:G/S | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
         block-dependent.hidden             kiln=_Z1fi:G/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
    DIFF block-dependent.ctor               kiln=_Z1fi:G/.text CTOR | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
    DIFF block-dependent.asm                kiln=L:G/.text | clang=_Z1fi:G/.text | g++14=_Z1fi:G/.text
         block-dependent-first.weak         kiln=_Z1fi:W/.text | clang=_Z1fi:W/.text | g++14=
         block-dependent-first.section      kiln=_Z1fi:G/S | clang=_Z1fi:G/S | g++14=
         block-dependent-first.hidden       kiln=_Z1fi:G/.text | clang=_Z1fi:G/.text | g++14=
         block-dependent-first.ctor         kiln=_Z1fi:G/.text CTOR | clang=_Z1fi:G/.text CTOR | g++14=_Z1fi:G/.text
         block-dependent-first.asm          kiln=L:G/.text | clang=L:G/.text | g++14=
    DIFF block-constexpr.weak               kiln=_Z1fv:W/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF block-constexpr.section            kiln=_Z1fv:G/S | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF block-constexpr.hidden             kiln=_Z1fv:G/HID/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF block-constexpr.ctor               kiln=_Z1fv:G/.text CTOR | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF block-constexpr.asm                kiln=L:G/.text | clang=_Z1fv:G/.text | g++14=L:G/.text
    DIFF default-arg-lambda.weak            kiln=_Z1fv:W/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF default-arg-lambda.section         kiln=_Z1fv:G/S | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF default-arg-lambda.hidden          kiln=_Z1fv:G/HID/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF default-arg-lambda.ctor            kiln=_Z1fv:G/.text CTOR | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF default-arg-lambda.asm             kiln=L:G/.text | clang=_Z1fv:G/.text | g++14=L:G/.text
    DIFF nsdmi-lambda.weak                  kiln=_Z1fv:W/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF nsdmi-lambda.section               kiln=_Z1fv:G/S | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF nsdmi-lambda.hidden                kiln=_Z1fv:G/HID/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF nsdmi-lambda.ctor                  kiln=_Z1fv:G/.text CTOR | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF nsdmi-lambda.asm                   kiln=L:G/.text | clang=_Z1fv:G/.text | g++14=L:G/.text
    DIFF concept.weak                       kiln=_Z1fv:W/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF concept.section                    kiln=_Z1fv:G/S | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF concept.hidden                     kiln=_Z1fv:G/HID/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF concept.ctor                       kiln=_Z1fv:G/.text CTOR | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF concept.asm                        kiln=L:G/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF two-functions.weak                 kiln=_Z1fv:W/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF two-functions.section              kiln=_Z1fv:G/S | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF two-functions.hidden               kiln=_Z1fv:G/HID/.text | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF two-functions.ctor                 kiln=_Z1fv:G/.text CTOR | clang=_Z1fv:G/.text | g++14=_Z1fv:G/.text
    DIFF two-functions.asm                  kiln=L:G/.text | clang=_Z1fv:G/.text | g++14=L:G/.text
    125 programs differ 84
