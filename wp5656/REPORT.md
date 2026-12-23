# WP-5656 step 1: `typeid` of a templated variable: cause, table, proposed fix

Compilers: kiln main 301d44dbb, clang 22 and 19, g++ 16.1; `-std=c++20`, x86_64 host. "Run" = observed; "reading" = from the
source only. The fix was tried as an uncommitted experiment ("exp"), on main and on WP-5599's head 1ec210356; nothing is committed.

## 1. Cause (confirmed by the experiment)

`Sema::mark_typeid_operand_evaluated` (`kiln_sema/src/rtti.rs:236`). The operand of `typeid` is parsed as an unevaluated operand. When
it turns out to be a glvalue of polymorphic class type, clang builds it again in the enclosing context; kiln keeps the nodes, clears
`non_odr_use_unevaluated`, and calls `mark_shared_expr_referenced`. For a variable that only queues the end-of-full-expression
decision (`pending_odr`: `USED`, constant or not). What naming a variable does AT THE NAME is never repeated:
- `note_var_referenced` (`templ/class.rs`), which instantiates or queues the definition. It ran once, in the unevaluated operand,
  where it returns early (`decl_only`). **So the definition is never instantiated.**
- `capture_at_decl_ref` / `note_this_use` (`lambda/capture.rs`), the implicit captures. This is WP-5658.

**Reference against object: there is no real difference, and the brief is wrong that the object member works.** The object's
definition is not instantiated either. Codegen folds `typeid(x)` of a class-typed variable to a constant (`typeid_most_derived`,
as clang), which hides it. Run on main:
- `typeid(*&A<int>::o)`, `typeid(a.o)`, `typeid(A<int>::w.p)`: link error. clang and g++ run.
- `template<class T> P vo = mk();` with `typeid(vo<int>)`: `vo<int>` is emitted zeroed, `mk()` never runs, and its destructor is still
  registered: silent wrong code. `typeid(*&vo<int>)` segfaults (null vtable pointer). Any other evaluated use of `vo<int>` repairs it.
- An initializer that is ill-formed for `T` is accepted silently (clang and g++: error).
The two link/run symptoms: a variable template specialization is emitted from its declaration (null reference: segfault), a static
data member is not (undefined reference).

**Template against non-template:** a DEPENDENT operand (`typeid(A<T>::r)`) is substituted twice, the second time evaluated, so naming
runs in full. A non-dependent operand inside a template (`typeid(A<int>::r)`) is shared with the pattern and fails as outside one (run).

## 2. Table

500 program pairs, made by a script: 5 kinds (variable template; static member template; static data member with an out-of-class
definition; inline static data member; local static of a function template) x reference / object x polymorphic / not x 28 places. Each pair:
(a) link, run, check the type and count runs of the initializer; (b) the initializer names `T::nope`, so it is an error exactly when
instantiated. "inst" / "none" = (b) says instantiated / not. "4 kinds" = all but the local static. Local statics never differ: their
initializer is instantiated with the function body in every compiler.

Polymorphic, 4 kinds (clang 19 = clang 22 except where noted):

| place | main, reference | main, object | clang 19/22 | g++ 16.1 | differs from clang |
|---|---|---|---|---|---|
| direct; parenthesized; lambda; generic lambda; namespace-scope initializer; default member initializer; default argument used by a call; non-dependent in a template (instantiated once, or twice) | none: SEGV (variable templates) or link error (members) | none, runs | inst, runs once | inst, runs once | YES, both |
| `*&x`; `a.x`, `pa->x`; subobject `x.p` | none: SEGV, `bad_typeid` or link error | none: SEGV or link error | inst | inst | YES, both |
| default argument, no call | none | none | reference inst, object none | inst | YES, reference |
| non-dependent, template never instantiated | none | none | reference inst, object none | none | YES, reference |
| discarded statement (`if constexpr (false)`) | none | none | reference inst (19 runs; 22 link error, its own bug), object none | none | YES, reference |
| dependent operand in a template | inst | inst | inst | inst | no |
| `sizeof`, `noexcept`, `decltype` of `typeid(x)` | none | none | none | none | no |
| the first two inside `static_assert`; `sizeof(typeid(x<T>))` in a template | **inst** | none | none | none | YES, reference: WP-5599 fixes |

Not polymorphic, 4 kinds: main and clang never instantiate, in all places above, except: dependent operand in a template, and the last
row, where main instantiates a REFERENCE (16 rows; clang: none; WP-5599 fixes them). g++ instantiates a non-polymorphic operand in
nearly every evaluated place; clang is the oracle.

Counts against clang 22, of 500: main 172; WP-5599's head 144 (WP-5599 already fixes 28: 12 polymorphic, 16 not); main + exp 58; WP-5599 + exp 30. The 30:
2 are the same error text with another file name; 4 are the discarded reference (equal to clang 19); 24 are control rows with NO `typeid`
(the same names in `&x<int>` in an uncalled default argument, an uninstantiated template, a discarded statement), where kiln already differs.
No cell that equals clang 22 without exp differs with it, on either base.

## 3. WP-5658: YES, the same cause, and it is wider than reported

The same function; the capture half is lost. Run on main:
- `[&]`, `[=]`, nested lambdas, generic lambdas, structured bindings, reference parameters: "reference to an unemitted local variable"; clang
  and g++ accept and return 0. An explicit `[n]` and the same lambda in a function template work on main.
- **`[&]{ return typeid(*this) == typeid(C); }`, `typeid(mem)`, `typeid(me())`: compiles, then SEGFAULTS** (`this` is not captured);
  `[this]` works.
- `[]{ typeid(g(n)); }` and a local class naming `n`: the same internal text instead of clang's "cannot be implicitly captured".
- `[&]{ typeid(q); }` of a local object runs, but `q` is not captured, so the closure differs from clang's.
With exp all of these match clang (accepted programs return 0; the errors have clang's text). One program stays wrong:
`[&](auto x){ return typeid(g(n + x)) == typeid(P); }`. g++ accepts, clang 19/22 reject, kiln prints the internal text (main and exp).

## 4. Proposed fix (one package for WP-5656 and WP-5658)

1. `rtti.rs`, `mark_typeid_operand_evaluated`: for each name whose flag it clears, left to right, do the at-the-name half:
   `note_var_referenced`, the `ref_odr_at_build` mark (clang decides a reference's constant use before instantiating it), captures,
   potential captures in a generic lambda; `note_this_use` for `this`. Names built evaluated (a substituted operand) are not repeated.
2. The same function returns early when the `typeid` is itself unevaluated: names keep `non_odr_use_unevaluated`, as in clang's dump
   (main clears it), and an enclosing evaluated `typeid` then finds them. Without this, `typeid(f(typeid(A<int>::r).name()))` stays wrong (run).
3. Its caller in `rtti.rs`: the `-Wpotentially-evaluated-expression` warning comes after the marking (clang's order against capture errors).
4. `templ/subst/shared.rs`: an instantiation that shares the operand queues a still pending definition, left to right. A non-constant
   object is NOT queued at the template definition or in an uncalled default argument, as clang.
5. `templ/class.rs`: `queue_default_arg_uses` does the same for a used default argument; `enter_inst_context` saves and clears the open
   default-argument record. That is an existing bug the fix would otherwise expose: `bool g(const void *t = &vr<int>)`, never called, is
   a link error on main (`mk<int>` undefined), because uses in `vr<int>`'s initializer are deferred with the argument. exp fixes it.

**Base: WP-5599's head.** Not because its stack changes the right place: it does not (`rtti.rs` is untouched there, the bug is identical,
and exp works on main). The reason is acceptance: 28 rows of the table, and "the WP-5599 matrix rerun: 0 differences", can pass only with
WP-5599. The two merge without a text conflict in all three files (run); two reads of `unevaluated` in `rtti.rs` become `in_unevaluated()`.
If WP-5599 will not land soon, main works too, with the 28 rows named as open.

Risks, and what exp showed (run):
- Dynamic initialization order: a program with 13 variables prints the same order as with `&x` in place of `typeid(x)`. Both differ from
  clang in one existing way (a constant-candidate reference named only in a template instantiation comes too early).
- Constant against non-constant reference initializer, `constexpr` member, missing definition, nested `typeid`, closure layout: IR equal to
  clang 22 after dropping attributes, metadata and comments. Not equal: a definition seen after the use (documented kiln deviation; main differs
  too), and `*&` of an `extern` object (main has the same 15 lines).
- `typeid` in a template instantiated twice: one instantiation, one run.
- Non-polymorphic operand: no new instantiation in any row.
- aarch64: one file with both brief shapes, two objects and one capture, `--target=aarch64-unknown-linux-gnu`: IR equal to clang 22 (main: 144
  lines differ). Not executed there.
- A precompiled header with `vr<int>`, both default arguments and a shared operand: exp returns 0 with the PCH and with `-include`.
- Conformance, main + exp, x86_64, 3552 tests (temp.*, expr.*, related directories, every test containing `typeid`): 3529 passed, 0 failed,
  8 expected failures, 15 skipped.
Formats: PCH and image formats do not move (reading: only the transient `SavedState` gains a field). Written-reference dumps CAN change
for files with such a `typeid` (reading: `note_var_referenced` also records key uses); the goldens must be run.

Tests to add: run tests for both programs, `*&` / member / subobject objects, variable template object value, default argument (called or
not), default member initializer, used in a template (twice, never), nested `typeid`; captures (`&`, `=`, nested, generic, binding, `this`);
diagnostics for no capture-default and for a local class; no instantiation (non-polymorphic, `sizeof`, `noexcept`, `decltype`) with an
ill-formed initializer; IR tests (constant / non-constant reference, order, closure layout); AST test for `sizeof(typeid(x))`; the default-argument
link error without `typeid`. Size: about 80 lines of product code (exp: 76 added, 2 removed, 3 files), about 15 tests, one spec paragraph (sema.md §5.6).

## 5. Found beside it, not part of the fix

- 16 of the 24 control rows (the other 8 are discarded references, equal to clang 19): an OBJECT named by `&x<int>` in an uncalled default argument or uninstantiated template is instantiated (clang: not).
- `sizeof(typeid(x))`, polymorphic: kiln warns `-Wunevaluated-expression`, clang 19/22 do not. A nested `typeid` lacks one clang warning.
- A non-dependent use of an undefined variable template in a template: kiln warns once at most, clang once per instantiation; with
  `typeid` of an object kiln gives no warning, with exp too.

## 6. Not run

All-headers instantiation counts; WP-5599's own matrix; the whole conformance corpus; conformance on WP-5599 + exp; written-reference
goldens, keys sweep and census; `cargo test`; modules; execution on aarch64; compatibility level 19; standards other than C++20.
