# spec: contracts (P2900R14, `pre` / `post` / `contract_assert`)

Standard: [basic.contract] ([basic.contract.general],
[basic.contract.eval], [basic.contract.handler]), [dcl.contract.func],
[dcl.contract.res], [stmt.contract.assert], [basic.scope.contract],
[expr.prim.id.unqual]/7 and [expr.prim.this]/2 (const-ness in a
predicate), [dcl.fct.def.coroutine]/6, [dcl.fct.def.coroutine]/7 (the return object), [temp.expl.spec]/12,
[intro.defs] (contract violation, contract-violation handler), [cpp.predefined]
(`__cpp_contracts`). Draft: the Croydon DIS (C++26 as balloted;
https://eel.is/c++draft/). Papers: P2900R14 with the Kona amendments.
Status: parsed, analysed and dumped (WP-706); evaluated in the Oven and
in codegen, with kiln's violation handler where the standard library
has none (WP-707, §6); coroutine postconditions and the remaining sema
rules (WP-755). This file is the
contract; spec/ast.md §4 and §6, spec/driver.md (Options) and
spec/sema-templates.md (substitution) point here.

The oracle is GCC 16.1 (`oracle: gcc` tests, spec/harness.md "GCC
oracle"). It implements P2900 at `-std=c++26` with no extra flag; clang
19 and 22 do not, so every contracts test is `skip(clang)`. Where GCC
disagrees with the wording kiln follows the wording and §9 lists the
divergence.

## 1. Scope

In: function contract specifiers (`pre`, `post`, with or without a
result name) on every kind of function declarator (namespace scope,
block scope, members, out-of-line member definitions, friends, function
templates, lambdas, coroutines), the `contract_assert` statement, the
const-ness rules of a predicate, the redeclaration rules, template
instantiation of the specifiers, the ast-dump, the evaluation-semantic
driver knob and `__cpp_contracts` (`202502L` at C++26; absent before;
`kiln_pp/src/predef.rs` KILN_FEATURES).

**`-f[no-]contracts` (WP-1463).** GCC 16.1's flag, the last one wins
(`PredefArgs::contracts_for`, `Sema::contracts`, `PredefConfig::contracts`):
contracts are on exactly at C++26 by default; `-fcontracts` turns them on
in any earlier C++ mode (`pre`/`post` introduce function contract
specifiers and `__cpp_contracts` is `202502L`), `-fno-contracts` turns
them off at C++26 (`pre`/`post` are plain names, `contract_assert` is
not a keyword, `__cpp_contracts` is undefined). Before C++26
`contract_assert` stays an ordinary identifier with `-fcontracts`, as
in GCC (which says "not declared"). C mode ignores the flag. The flag is
part of a PCH's and a module's configuration (`pp_cmd` lang fields).

Out (WP-707): evaluation in the Oven and in codegen, the violation
handler and `<contracts>`. Out (later): P3598 (splices in contract
predicates), contract labels, per-assertion semantics.

## 2. Lexing

`contract_assert` is a keyword at C++26 unless `-fno-contracts`
(`Parser::new`; `kiln_pp/src/builtin.rs`; at
`-fclang-compat=22`, as at 19, `__is_identifier(contract_assert)` is 0
at C++26 and 1 before, and it is an ordinary identifier before C++26).
`pre` and `post` are identifiers with a special meaning in one place
only: `pre` or `post` followed by `(` or by `[[`, in the position of §3
(`Parser::at_contract_spec`, `kiln_parse/src/contracts.rs`), where
contracts are on (C++26 or `-fcontracts`, §1). Anywhere else they are
plain names, also at C++26.

## 3. Grammar and placement (kiln_parse `contracts.rs`)

```
function-contract-specifier-seq: function-contract-specifier+
function-contract-specifier:
    pre attribute-specifier-seq? ( conditional-expression )
    post attribute-specifier-seq? ( result-name-introducer? conditional-expression )
result-name-introducer: attributed-identifier :
assertion-statement:
    contract_assert attribute-specifier-seq? ( conditional-expression ) ;
```

- **Position** ([dcl.decl.general]): after the trailing return type and
  the trailing requires-clause of a function declarator; in a member
  declaration also after the virt-specifiers, before a pure-specifier,
  `= default`, `= delete` or the body; in a lambda after the trailing
  return type and requires-clause, before the body. A seq on a
  declarator that is not a function declarator is not recognised (the
  tokens are then a syntax error, as in GCC).
- **Late parsing.** The seq is captured as tokens where it is written
  and replayed once the function is declared, so the result name's type
  is the declared return type ([dcl.contract.res]/1). A member's seq is
  a complete-class context ([class.mem.general]/7) and is replayed with
  the default arguments and noexcept-specifier after the class. A
  definition whose return type is deduced replays it after the body
  ([dcl.contract.res]/2), so `r` has the deduced type.
- **Attributes** after `pre`, `post`, `contract_assert` or on the
  result name are parsed and ignored with the warning
  `parse_contract_attribute_ignored` (group `-Wignored-attributes`), as
  GCC does.
- **Predicate**: a *conditional-expression*, so an unparenthesised
  assignment or comma is a syntax error ([dcl.contract.func]/1).
- **Where a seq may appear** ([dcl.contract.func]/3-6):
  - only the first declaration introduces the assertions; a later
    declaration repeats the same seq (§5) or has none;
  - not on a deleted function or one defaulted on its first
    declaration ([dcl.contract.func]/6);
  - not on a virtual function ([dcl.contract.func]/6 of the DIS; see §9);
  - coroutines may carry one, but a postcondition may not odr-use a
    non-reference parameter ([dcl.fct.def.coroutine]/6).

## 4. AST (kiln_ast)

- **`StmtKind::ContractAssertStmt`** is every contract assertion:
  `contract_assert` in a body, and each `pre`/`post` of a function.
  Builder `contract_stmt(kind, cond, result, loc)`; `a` = the predicate
  (contextually converted to `bool`, a full-expression), `b` = the
  postcondition's `ContractResultName` decl (0: none), `loc` = the
  keyword, `aux` bits 0-1 = `ContractKind` (`Assert` 0, `Pre` 1, `Post`
  2; `ContractKind::MASK`), bits 2-3 = the evaluation-semantic slot
  (`SEMANTIC_SHIFT`; always 0 = the translation unit's semantic until a
  per-assertion semantic exists, §6). Accessors on `StmtArena`:
  `contract_kind`, `contract_cond`, `contract_result_name`,
  `contract_semantic_slot`.
- **`decls.cold.contracts: ColdMap<DeclId, ListId>`**: the
  `ContractAssertStmt`s of the function contract specifiers, in written
  order, keyed by the declaration that wrote them (a redeclaration that
  repeats a seq gets its own list; one that omits it gets none).
  `Ast::function_contracts(f)` is the list on `f`, else on
  `Ast::contract_first(f)`: its first declaration, except for an explicit
  specialization, whose redeclaration chain starts with the implicit
  declaration made by deduction or class instantiation; there it is the
  first *written* declaration, because the template's seq has no effect
  on an explicit specialization ([temp.expl.spec]/12, P2900R14 §3.4.7),
  which has only its own (WP-755). `contract_param_aliases` uses the
  same declaration. A function template's seq is on its pattern; an
  instantiated specialization gets its own substituted list. The
  `has_contracts` function flag is set on every declaration that carries
  a list.
- **`DeclKind::ContractResultName`**: the result binding of `post(r :
  ...)`, of the function's return type as written (a pattern's is
  `const T`, not the canonical `type-parameter-0-0`), named as a `const` lvalue
  ([dcl.contract.res]/1); its scope is that postcondition only
  ([basic.scope.contract]); its context is the function.
- **`Ast::contract_semantic`**: the translation unit's
  `ContractSemantic` (`Ignore`, `Observe`, `Enforce` default,
  `QuickEnforce`), set from `ParseOptions::contract_semantic`.
  `ContractSemantic::checks()` is false only for `Ignore`.

## 5. Sema rules (kiln_sema `contracts.rs`)

- **Predicate**: contextually converted to `bool`
  ([dcl.contract.func]/2, [stmt.contract.assert]/1) and a
  potentially-evaluated full-expression; a predicate that does not
  convert is the usual conversion error. The assertion is analysed
  between `act_on_start_contract` and `act_on_end_contract` (function
  specifiers) or `act_on_start_contract_assert` (statements).
- **Result name and parameters** ([basic.scope.contract]/2.1, WP-1463):
  a result name that is not name-independent (`_`) and has the name of
  a parameter of its function is `sema_param_redefinition` ("redefinition
  of parameter 'r'"). In a templated function the result name is in a
  dependent context (`DEPENDENT_CTX`), so a predicate naming it is
  rebuilt for each specialization even when it is not dependent.
- **Implicit `this` in a constructor's precondition or a destructor's
  postcondition** ([expr.prim.id.general]/2, [over.call.func]/3.1,
  WP-1463): there a potentially-evaluated id-expression made into
  `(*this).m` of the class, and an unqualified call that selects a
  non-static member function, are `sema_contract_implicit_this`
  (`Sema::check_contract_implicit_this`, from `implicit_member_ref` and
  `finish_member_winner`); `this->m`, a static member and an
  unevaluated operand (`sizeof(m)`, the paragraph's Example 1) are fine.
  A lambda in the predicate that names a member through its captured
  `this` makes the transformation in the predicate and is diagnosed too
  (current class: the constructor's).
- **Implicit const-ness** ([expr.prim.id.unqual]/7): an id-expression in
  the predicate that names a variable (parameter, local, static local,
  global, member of an anonymous union), a structured binding or a
  reference template parameter declared outside the assertion has its
  type made `const` (a reference names a `const` object; a pointer
  becomes a const pointer, the pointee is unchanged). A result name is
  always `const`. `this` is a pointer to const ([expr.prim.this]/2), so
  every non-static member access through it is const. The rule follows
  the name into lambdas in the predicate: a by-reference capture and an
  implicit capture name the outer entity and stay const, and `this` in
  such a lambda is a pointer to const; only a by-copy capture of a
  `mutable` lambda declared in the predicate is a member of the closure
  and is modifiable. Such a lambda captures the function's parameters
  and the result binding like any local entity of the enclosing
  function ([expr.prim.lambda.capture]/3.3, [basic.pre]/9; explicitly,
  `[=]`, `[&]`, by copy and by reference), and the captures carry the
  same const-ness (WP-755). Watermark: a declaration whose index is below
  `ContractCtx::watermark` was declared outside the assertion.
- **Splices** ([expr.prim.splice]/2.5, P3598R0, with `-freflection`):
  a splice-expression `[: r :]` in the predicate that designates such a
  variable or structured binding is built through the same decl
  reference (`act_on_splice_expr` -> `build_decl_ref`) and gets the same
  const type, also when `r` is a template argument (on the
  instantiation); `this->[: ^^C::m :]` is const through `this`. A splice
  designating an object (`[: std::meta::object_of(^^v) :]`, /2.3) keeps
  the object's type: `splice_object_expr` builds it with the contract
  context cleared, so it is the visible way to modify a variable from a
  predicate, as the paper intends (WP-765).
- **Implicit captures only for contract assertions**
  ([expr.prim.lambda.closure]/10): a lambda whose implicit capture of a
  local entity (a variable, a structured binding, `*this`) has every
  potential reference in its call operator's function contract
  assertions or in assertion-statements of its body is ill-formed:
  `sema_contract_only_implicit_capture` ("'i' is not implicitly captured
  by a contract assertion", GCC's words; for a variable with the note
  "'i' declared here") at the first such reference, once per lambda and
  entity, checked when the lambda ends (`check_contract_only_captures`).
  A reference from a lambda nested in the assertion counts for every
  enclosing lambda the capture passes through (Example 6, f7); one
  outside any assertion, before or after, makes the capture ordinary.
  Each new implicit capture made inside an assertion is recorded per
  lambda (`LambdaScope::contract_caps`, `note_contract_capture_use` in
  `lambda/capture.rs`) and dropped at a reference outside the
  assertions. A reference that is not an odr-use (a constant's value)
  captures nothing and is not diagnosed. In a template the check runs
  on the definition (the pattern's lambda captures as written) and an
  instantiation does not report it again; a nested lambda reported for an entity is not
  reported again for its enclosing lambda (WP-765).
- **Modification**: assigning to (or incrementing) a name that is const
  only by the rule above reports `sema_contract_const_modify` ("cannot
  modify 'x' in a contract predicate: it is implicitly const"), for a
  plain name and for a member accessed through `this`; anything else
  that is const keeps the ordinary diagnostic. Calling a non-const
  member function through `this` is the ordinary "'this' argument has
  type 'const X'" error.
- **Result name** ([dcl.contract.res]): `post(r : ...)` on a function
  returning cv `void` is `sema_contract_result_void`; on a non-template
  function with an undeduced placeholder return type it may appear only
  on the definition (`sema_contract_result_deduced`); `r` in a `pre` is
  not declared (it is an ordinary unqualified name there).
- **Postcondition parameters** ([dcl.contract.func]/7): a non-reference
  parameter odr-used by a postcondition is `const` on every declaration
  of the function, also the ones without a seq; an array or function
  parameter is adjusted to a pointer and is never const in this sense
  (`sema_contract_post_nonconst_param` at the parameter, once per
  parameter; the parameter stays valid, so the body and a constant
  evaluation are unaffected). In a template (a function template, a
  member or a friend of a class template) a parameter of non-dependent
  type is checked on the definition, once (its instantiations do not
  report it again: `post_param_pattern_locs`); one of dependent type at
  instantiation. A friend redeclaration is checked too, with or without
  a seq (`check_friend_without_contracts` in `kiln_parse/src/class.rs`);
  a non-dependent friend of a class template without a seq is checked
  on the definition against the namespace function it will redeclare
  (`pattern_friend_prev`, recorded in `friend_pattern_prev`) (WP-765).
  A friend whose parameter type is dependent (`template<class T> struct
  S { friend int m(T a); };` redeclaring `int m(const int a) post(r: r
  == a)`) is checked when its class is instantiated, against the first
  declaration's postconditions (`check_friend_post_params`, called from
  `templ/subst/decls.rs` `function_decl`; `S<int>` is ill-formed,
  `S<const int>` and a reference parameter are not) (WP-781).
- **Coroutines** ([dcl.fct.def.coroutine]/6): when the body turns out
  to be a coroutine, a postcondition that odr-uses a non-reference
  parameter is `sema_contract_coroutine_post_param` (once per
  parameter; not again as `sema_contract_post_nonconst_param`).
- **Redeclarations** ([dcl.contract.func]/4-5): a later declaration
  with a seq whose first declaration had none is
  `sema_contract_redecl_adds`; one with a different seq is
  `sema_contract_redecl_mismatch`, with a note at the first declaration.
  Two seqs are the same when they have the same kinds in the same order,
  a result name on both or neither, and equivalent predicates
  (`exprs_equivalent`, the redeclaration-equivalence of
  [temp.over.link], so renamed parameters and result names match).
- **Deleted, defaulted, virtual**: `sema_contract_deleted_or_defaulted`
  and `sema_contract_virtual` ([dcl.contract.func]/6: "A virtual
  function, a deleted function, or a function defaulted on its first
  declaration shall not have a function-contract-specifier-seq"); the
  seq is then dropped. A function is virtual when its first declaration
  is (declared `virtual` or overriding).
- **Explicit specializations** ([temp.expl.spec]/12,
  [dcl.contract.func]/4-5): the template's seq has no effect on an
  explicit specialization; its own first written declaration introduces
  its assertions, and a later redeclaration that adds a seq or differs
  is `sema_contract_redecl_adds` / `sema_contract_redecl_mismatch`, as
  for any function (`Ast::contract_first`).
- **Templates**: a function template's seq is analysed on the pattern
  (dependent predicates stay dependent) and substituted with the
  function (`templ/subst/contracts.rs`): `pattern_contracts` finds the
  declaration of the pattern that carries the seq, each assertion is
  re-run through `act_on_start_contract`/`act_on_end_contract` with the
  substituted predicate, and `install_instantiated_contracts` records
  the list on the specialization. A member of a class template is
  substituted with its class. A lambda rebuilt within a template
  substitutes the call operator's sequence after the body, with its
  parameters and captures in scope. A generic lambda retains the
  sequence on the rebuilt operator pattern for its own specializations.
  Each function contract specifier is a separately instantiated
  construct ([temp.decls.general]/3). For a non-generic lambda,
  [temp.inst]/13 instantiates the specifiers with the declaration of the
  call operator ([dcl.contract.func]/3). Separately instantiated
  constructs are outside the immediate context ([temp.deduct.general]),
  so an invalid substituted predicate is a hard error even in a
  requires-expression ([expr.prim.req.general]/5).
  The written names in the predicates use the same substitution evidence
  as in other function contracts (WP-5261).
- **Overloading**: the seq is not part of the function type or
  signature; it does not affect overload resolution, mangling or
  redeclaration matching ([dcl.contract.func]/9).

## 6. Evaluation (WP-707)

### 6.1 Semantics and the knob

The four semantics of [basic.contract.eval]/1: `ignore` (not evaluated;
the predicate is still odr-used), `observe` (checked; a violation calls
the handler and continues), `enforce` (checked; a violation calls the
handler, then contract-terminates), `quick_enforce` (checked; a
violation contract-terminates at once, no handler). The driver flag
`-fcontract-evaluation-semantic=ignore|observe|enforce|quick_enforce`
(GCC's spelling; `quick-enforce` accepted too; default `enforce`,
[basic.contract.eval]/3) sets `Ast::contract_semantic` for the whole
translation unit; any other value is "unsupported argument". A
`ContractAssertStmt` whose `aux` semantic slot is 0 uses it; slots 1-3
are reserved for a per-assertion semantic (a later extension) and are
never written today.

**No per-assertion semantic is required (WP-781).** [basic.contract.eval]/2:
"It is implementation-defined which evaluation semantic is used for any
given evaluation of a contract assertion." Note 1 adds that the range of
choices "need not allow all four evaluation semantics as possibilities"
and that the semantic "can differ for different evaluations of the same
contract assertion, including evaluations during constant evaluation";
/3 (recommended practice) asks only for an all-`ignore` and an
all-`enforce` translation option, `enforce` by default. A
translation-unit-wide choice is therefore conforming, and kiln's
implementation-defined choice ([intro.compliance]: documented here) is:
every evaluation of every contract assertion in a translation unit, at
run time and during constant evaluation, uses the semantic of
`-fcontract-evaluation-semantic=` (default `enforce`). GCC 16.1, the
P2900 oracle, offers the same and nothing finer: its contract options
are `-fcontracts`, `-fcontract-evaluation-semantic=`,
`-fcontracts-client-check=`, `-fcontracts-definition-check=`,
`-fcontract-checks-outlined`, `-fcontract-disable-optimized-checks`,
`-fcontracts-conservative-ipa` and `-fpreview=inclusiveincontracts`;
kiln accepts `-fcontracts` (§1), `-fcontracts-client-check=` and
`-fcontracts-definition-check=` (below) and diagnoses
`-fcontract-checks-outlined`, `-fcontract-disable-optimized-checks`
and `-fcontracts-conservative-ipa` as not supported (WP-1463; the
outlining is a code generation choice kiln has not implemented;
`-fpreview=inclusiveincontracts` is a D option);
it has no semantic attribute (it warns that attributes on a
function-contract-specifier are ignored) and no contract labels. A
per-assertion form (labels, P3400) is post-C++26 work; the `aux` slots
stay reserved for it.

**Where function contract assertions are checked (WP-1485).** GCC
16.1's two flags, as its behaviour on small programs shows (its
documentation says no more than the values), the last of each wins,
and any other value is "unsupported argument" (`Args::contract_checks`,
`kiln_ast::stmt::ContractChecks`):

- `-fcontracts-definition-check=on|off` (default `on`): whether a
  function evaluates its own preconditions and postconditions (§6.3).
  `off` leaves them out of its definition, in code generation and in
  constant evaluation (§6.4). `contract_assert` is not affected.
- `-fcontracts-client-check=none|pre|all` (default `none`): `pre` makes
  the caller evaluate the preconditions of each function it calls
  directly, at the call, after the arguments are evaluated and before
  the call; `all` also makes it evaluate the postconditions after the
  call returns normally, with the result name bound to the call's
  result. A constructor or destructor is never checked by the caller,
  nor is a call through a pointer to function or member function (the
  callee is not known). The assertions are those of the declaration the
  call names (the caller-visible one); the `contract_violation` is the
  callee's own (its source location, its `__PRETTY_FUNCTION__`). A
  virtual function has no function contract assertions in C++26
  ([dcl.contract.func]/6), so no virtual call is affected. The
  caller-side checks of a function with a non-throwing exception
  specification run inside a terminate scope: an exception the
  violation handler throws calls `std::terminate`, as if it left the
  function itself (GCC 16.1 does the same).
- Both on (`client-check=pre|all` with the default `definition-check=on`):
  a direct call evaluates the checked kinds twice, once on each side,
  as GCC does ([basic.contract.eval]/6 allows repetition).
- ABI: no symbol changes on either side; the caller's object gains only
  references to the handler (and `std::terminate`), exactly as a body
  with a `contract_assert` does (GCC 16.1 also emits a local
  `__tu_terminate_wrapper`; kiln calls `std::terminate` directly).
  Translation units compiled with different settings therefore link
  and each check runs where its own unit says: a caller with
  `client-check=none` calling a definition compiled with
  `definition-check=off` checks nothing.

### 6.2 Today (WP-707)

- Every semantic is implemented in codegen (§6.3) and the Oven (§6.4).
  `ignore` emits and evaluates nothing (the predicates are still
  odr-used, so they are instantiated and checked).
- A function without contract assertions pays nothing in either: no
  extra IR, no extra Oven bytecode or per-call work
  (`checking_semantics_cost_nothing_without_contracts`,
  `tests/stress/contracts-constexpr-1e6.cpp`).
- Coroutines (WP-755): the preconditions are checked at entry, before
  the frame is allocated; the postconditions are checked once, when the
  coroutine first returns to its caller (the ramp returns), after
  `get_return_object()`, the initial suspend and, for a coroutine that
  does not suspend initially, its run to the first suspension; the
  result binding denotes the return object (P2900R14 §3.5.2,
  [dcl.fct.def.coroutine]/7). In codegen the check sits in the
  function's return block, which follows `llvm.coro.end`, so the resume
  and destroy clones never reach it. The Oven never evaluates a
  coroutine (a coroutine is not constexpr, [dcl.constexpr]/3,
  [expr.const]/5.23; `kiln_oven/src/compile.rs` traps on the body), so there
  is nothing to check there.
- Contracts on the first declaration of a function and evaluated for a
  later definition name the first declaration's parameters; codegen and
  the Oven alias them to the definition's
  (`Ast::contract_param_aliases`).

### 6.3 Codegen (callee side, as GCC)

The callee-side checks below are left out under
`-fcontracts-definition-check=off`. The caller-side checks of
`-fcontracts-client-check=` (§6.1) are emitted at each direct call
(`emit_call_inner`, and `emit_method_call` for a member function;
`Cg::client_checked`, `emit_client_pre`, `emit_client_post`): each
parameter of the called declaration (and of the one its assertions are
written on) is bound to its argument (a scalar spilled to a temporary,
an aggregate's argument temporary), `this` to the object argument, and
the result name to the result (a scalar spilled to a temporary, a class
to its result object, made a temporary when the call has none); the
caller's own bindings are restored after the call. The predicates are
then emitted exactly as in the callee, as below. The constant-folding
prepass also scans the assertions of a declaration that has no
definition in the unit. The calls a new- or delete-expression makes
to its allocation and deallocation functions are checked too
(`emit_new_delete_call`); which implicit calls are checked, against
GCC 16.1, is the table in spec/codegen.md, "Caller-side contract
checks". A function template specialization, or a member of a class
template specialization, whose definition is not instantiated in the
unit (its template has no definition there, or an explicit
instantiation declaration keeps it out) gets its assertions
instantiated from the template's declaration when it is used, without
a body, and only under a client check
(`Sema::instantiate_declared_contracts`, WP-1520); a call naming an
explicit specialization's first declaration checks the assertions of
its first written declaration (`Ast::contract_first`).

- Preconditions are evaluated in order at function entry, after the
  parameters are initialised and before the body (and before a
  constructor's mem-initializers); postconditions at each normal return
  after the result object is initialised and local objects are
  destroyed, with the result name bound to the result object (or the
  returned reference); `contract_assert` where it stands. Exits by an
  exception skip postconditions ([dcl.contract.func]/1).
- A violation is a false predicate or an exception escaping it
  ([basic.contract.eval]/7). The predicate is evaluated in a scope whose
  exception handler records detection mode `evaluation_exception` and
  makes the handler run inside that implicit handler
  ([basic.contract.eval]/12).
- The handler ABI is libstdc++'s, which GCC 16.1 uses: a constant
  `std::contracts::contract_violation` object (fields `_M_version` = 1,
  `_M_assertion_kind` (pre 1, post 2, assert 3), `_M_evaluation_semantic`
  (ignore 1, observe 2, enforce 3, quick_enforce 4), `_M_detection_mode`
  (predicate_false 1, evaluation_exception 2), `_M_comment` = the
  predicate's source text, `_M_src_loc_ptr` = a
  `std::source_location::__impl` for the assertion, `_M_ext` = null) in
  read-only data, passed to the replaceable
  `void handle_contract_violation(const std::contracts::contract_violation&)`
  (`_Z25handle_contract_violationRKNSt9contracts18contract_violationE`;
  the default, which libstdc++ provides, calls
  `invoke_default_contract_violation_handler`). Under `enforce` a normal
  return from the handler contract-terminates with `std::terminate()`
  ([basic.contract.eval]/9, 13); `quick_enforce` calls `std::terminate()`
  directly ([basic.contract.eval]/10). An exception from the handler of
  a function contract assertion behaves as if thrown by the function
  ([basic.contract.eval]/17).
- Code (`kiln_codegen/src/contracts.rs`): `emit_preconditions` runs from
  the function prologue, after the parameters are stored and before
  the body; `emit_postconditions` from the return block, after the
  locals' cleanups, with the result name bound to the return slot (for
  a reference result, the returned reference). A thunk, a delegating
  destructor variant and a lambda's static invoker do not check (the
  function they forward to does). Each check is a branch to a cold
  violation block; the `contract_violation` object (`.contract`, with
  its `.contract.loc` source location `{file, function, line,
  column}`, where the function is clang's `__PRETTY_FUNCTION__` and
  the column is the keyword's; in a macro invocation, line and column
  are where the outermost invocation starts, as in GCC 16.1, spec/ast.md
  §5.8 "Position") is a private constant, one per
  assertion and detection mode. Under `observe`/`enforce` the predicate
  runs in an implicit `catch (...)` whose handler calls
  `handle_contract_violation` with detection mode
  `evaluation_exception` (`__cxa_begin_catch`/`__cxa_end_catch`
  around it, so `std::current_exception()` is the exception and an
  exception from the handler propagates); under `quick_enforce` an
  escaping exception reaches a terminate scope. `-fno-exceptions`
  drops the implicit handler.
- **The handler (libc++ and libstdc++ < 16).** The selected standard
  library either ships `<contracts>` (libstdc++ 16) or not (libc++ 19
  and 22, libstdc++ 14). kiln decides per compile, in the driver
  (`Toolchain::stdlib_ships_contracts`, a `contracts` file in one of
  the stdlib's include directories), and passes
  `CodegenOptions::contract_default_handler`:
  - Without one, kiln's own `resource/include/contracts` serves (the
    resource directory is searched after the stdlib's, so a stdlib
    header always wins). It declares `std::contracts` with
    libstdc++'s layout and ABI (`assertion_kind`,
    `evaluation_semantic`, `detection_mode`, `contract_violation` with
    `kind()`, `semantic()`, `mode()`, `comment()`, `location()`,
    `is_terminating()`, and
    `invoke_default_contract_violation_handler`), and defines
    `__cpp_lib_contracts` (202502L). A module that checks an
    assertion also gets weak definitions of
    `handle_contract_violation` (calls the default) and of
    `invoke_default_contract_violation_handler` (also when only
    referenced), which flushes `stdout` and prints GCC's message to
    `stderr`:
    `contract violation in function F at FILE:LINE: COMMENT` and
    `[assertion_kind: K, semantic: S, mode: M, terminating: yes|no]`.
    A user's (strong) definition replaces either at link time; no
    runtime library is needed.
  - With one, kiln emits no default: the program links the stdlib's
    handler (libstdc++ 16: `handle_contract_violation` is a weak
    definition in `libstdc++exp.a`, member `contract26.o`, with
    `invoke_default_contract_violation_handler`). GCC 16.1's `g++` adds
    `-lstdc++exp` only when `-fcontracts` or `-fno-contracts` is on its
    command line (not for a plain `-std=c++26`, where `g++` fails to
    link a program that checks an assertion); kiln++'s link does the
    same (spec/driver.md "Link options", WP-1463).

  The alternatives were rejected: libstdc++'s handler cannot be
  linked into a libc++ program (a second C++ runtime), and
  `std::terminate` only would break `observe` and the replaceable
  handler ([basic.contract.handler]).

### 6.4 The Oven

- In a manifestly constant-evaluated context
  ([basic.contract.eval]/7-8): under `ignore` the assertion is skipped;
  under a checking semantic the predicate is evaluated, and a false
  predicate, an exception, or a predicate that is not a core constant
  expression is a violation. Under `enforce` and `quick_enforce` it is
  an error: "contract predicate is false in constant expression" (GCC's
  wording; "contract condition is not constant" for a non-constant
  predicate), with the call-stack notes. Under `observe` it is a
  warning with the same text and evaluation continues.
- In a context that is not manifestly constant-evaluated (a tentative
  constant initialisation, `__builtin_constant_p`), a violation makes
  the evaluation non-constant and the code falls back to run time,
  where codegen's checks apply; nothing is diagnosed (GCC agrees).
- The Oven evaluates predicates with the same step, depth and memory
  budgets as the rest of the evaluation; a predicate's side effects are
  allowed only on objects whose lifetime began in the evaluation (the
  usual rule). A postcondition reads the result object in place.
- A function's preconditions (postconditions) are checked where some
  side checks them at run time: `-fcontracts-definition-check=on`, or
  `-fcontracts-client-check=pre|all` (`all`) and the function is not a
  constructor or destructor (`ContractChecks::evaluation_checks`, via
  `SemaBridge::contract_checks`; WP-1485). The Oven decides per
  function, not per call, so a call through a pointer is checked too;
  [basic.contract.eval]/2 makes the choice implementation-defined for
  each evaluation, so either is conforming. GCC 16.1 rejects such a
  constant evaluation with `client-check=all` and
  `definition-check=off` ("call to non-constexpr function", its
  caller-side wrapper is not `constexpr`), a GCC bug.
- Code: the predicates are compiled once, into the function's own
  bytecode (`kiln_oven/src/compile.rs` `scan_contracts`,
  `contract_check`, `check_posts`): preconditions after the parameter
  prologue, postconditions at each normal return after the locals are
  destroyed, with the result register (or, for a reference or class
  result, its address) bound to the result name. A false predicate
  executes `Op::ContractFail`; under `observe` the predicate runs as a
  trial (`Op::ContractTrial`) so a non-constant predicate can be
  reported and evaluation go on. Under `ignore` nothing is compiled.
- A variable's initializer that is not `constexpr`/`constinit` is
  first tried with every assertion ignored ([expr.const.init]/4.1);
  only if that is constant is it evaluated again with the semantic
  (`Oven::check_contract_init`; sema calls it only in a translation
  unit that has contract assertions).

## 7. ast-dump

`-fdump-ast` (spec/ast-dump.md) prints a function's specifiers as
children of its `FunctionDecl` (or the lambda's `LambdaExpr`), after
the `ParmVarDecl`s and before the body, in written order:

```
|-ContractAssertStmt pre
| `-BinaryOperator 'bool' '>'
|   |-ImplicitCastExpr 'int' <LValueToRValue>
|   | `-DeclRefExpr 'const int' lvalue ParmVar 'a' 'int'
|   `-IntegerLiteral 'int' 0
|-ContractAssertStmt post
| |-ContractResultNameDecl referenced r
| `-BinaryOperator 'bool' '>'
|   ...DeclRefExpr 'const int' lvalue ContractResultName 'r'
```

A `contract_assert` is `ContractAssertStmt assert` in its compound
statement. A DeclRefExpr in a predicate shows the const-ified type and,
after the decl, the declared type. clang has no such nodes, so the
`ast` tests are goldens (`oracle: none`).

## 8. Diagnostics

| id | text |
|---|---|
| `parse_contract_attribute_ignored` | warning: attributes are ignored on 'contract_assert' / function contract specifiers |
| `sema_contract_const_modify` | cannot modify 'x' in a contract predicate: it is implicitly const |
| `sema_contract_coroutine_post_param` | a postcondition of a coroutine cannot odr-use the non-reference parameter 'x' |
| `sema_contract_implicit_this` | a precondition of a constructor / postcondition of a destructor cannot access a member through an implicit 'this'; write 'this->' explicitly |
| `sema_contract_deleted_or_defaulted` | deleted/defaulted function cannot have function contract specifiers |
| `sema_contract_only_implicit_capture` | 'x' is not implicitly captured by a contract assertion (note: 'x' declared here) |
| `sema_contract_post_nonconst_param` | a value parameter used in a postcondition must be const |
| `sema_contract_redecl_adds` | declaration adds function contract specifiers to 'f' (note: previous declaration) |
| `sema_contract_redecl_mismatch` | function contract specifiers of 'f' do not match the previous declaration (note) |
| `sema_contract_result_deduced` | postcondition with a result name on a function with a deduced return type must appear on its definition |
| `sema_contract_result_void` | function does not return a value to test |
| `sema_contract_virtual` | function contract specifiers cannot be added to virtual functions |

Oven (§6.4): `oven_contract_predicate_false` /
`oven_contract_condition_not_constant` (errors, enforce and
quick_enforce) and their `_observe` warnings, as notes of the
evaluation's failure with the call stack.
Driver: `unsupported argument 'v' to option '-fcontract-evaluation-semantic='`
(and `-fcontracts-client-check=`, `-fcontracts-definition-check=`);
`'-fcontracts-client-check=all' is not supported by kiln` for the GCC
values and options kiln does not implement (§6.1).

## 9. Known gaps, divergences and open questions

Divergences from GCC 16.1 (kiln follows the wording; the tests have no
oracle):

- GCC accepts a seq on a deleted or defaulted function;
  [dcl.contract.func]/6 forbids it (`p6-deleted-defaulted.cpp`).
- GCC does not const-ify names inside a lambda in a predicate, makes an
  explicit by-copy capture `[n]` const but not an implicit `[=]` one,
  and rejects naming a parameter in such a lambda; kiln applies
  [expr.prim.id.unqual]/7 throughout (`const-lambda.cpp`,
  `mutable-copy-capture.cpp`).
- GCC accepts a coroutine postcondition that odr-uses a value
  parameter; [dcl.fct.def.coroutine]/6 forbids it.
- GCC reports an exception escaping a predicate as detection mode
  `predicate_false`; [basic.contract.eval]/7 makes it
  `evaluation_exception`, which kiln reports
  (`run-evaluation-exception.cpp`). Both run the handler inside the
  implicit handler.
- The handler's function name is clang's `__PRETTY_FUNCTION__`
  (`int f(const int)`, `[T = int]`, `auto main()::(lambda)::operator()(int)
  const`), not GCC's (`int f(int)`, `[with T = int]`,
  `main()::<lambda(int)>`); the comment is the predicate's source text
  as written (with macro names when the predicate is inside a macro
  argument, else the outermost expansion's text), where GCC
  pretty-prints the expression.
- kiln's default handler flushes `stdout` first; libstdc++'s writes
  through `std::cerr`, which is tied to `std::cout`, so the visible
  order is the same for `printf`-only programs.

Divergences recorded by WP-755 (`oracle: none` unless noted):

- GCC rejects naming a parameter (or the result binding) in a lambda in
  a predicate; kiln captures it ([expr.prim.lambda.capture]/3.3: a
  parameter is a local entity of the function, and the predicate is in
  its scope; `lambda-capture-params.cpp`, `run-lambda-capture.cpp`).
- GCC does not diagnose an explicit specialization whose redeclaration
  adds a seq or has a different one, and drops the seq of the
  specialization's first declaration when the definition omits it;
  kiln applies [dcl.contract.func]/4-5 to the specialization's own
  declarations and checks the first one's seq at every call
  (`p4-explicit-spec.cpp`, `run-explicit-spec.cpp`).
- GCC reports the postcondition-parameter const rule at the predicate's
  use of the parameter; kiln reports it at the parameter of each
  offending declaration, including a friend redeclaration without a seq
  and the earlier declaration when a friend redeclaration adds the seq
  (`p7-friend-redecl.cpp` is compared with GCC on the verdict only, as
  every `oracle: gcc` compile-fail test is).

Divergences recorded by WP-1463 (found running GCC's C++ testsuite):

- [expr.prim.id.general]/2 Example 1: `C() pre(sizeof(b) > 0)` is OK
  (the operand is not potentially evaluated); GCC 16.1 rejects it. GCC
  accepts a member named through a lambda's captured `this` in a
  constructor's precondition; kiln rejects it (the transformation is in
  the predicate) (`expr.prim.id/contract-implicit-this-kiln.cpp`).
- A friend redeclaration's seq is a complete-class context of the class
  that declares the friend ([class.mem.general]/7), so it finds a static
  member declared later; GCC reports "not declared".
- An explicit specialization whose definition adds a seq to a first
  declaration without one, and a friend redeclaration with a different
  seq, are ill-formed (§5 "Redeclarations"); GCC accepts both.

Divergences recorded by WP-765:

- P3598R0 ([expr.prim.splice]/2.5): GCC 16.1 const-ifies a splice of
  an object (`[: std::meta::object_of(^^g) :]`, /2.3) as well; the
  wording const-ifies only a splice designating a variable or a
  structured binding, so kiln lets the object splice modify `g`
  (`expr.prim.splice/contract-constify-object.cpp`, no oracle). GCC also
  misses the const-ification of a splice whose reflection is a template
  argument (`t<^^g>`); kiln reports it on the instantiation
  (`contract-constify.cpp` is compared on the verdict only).
- [expr.prim.lambda.closure]/10: GCC 16.1 does not diagnose a capture
  that reaches the assertion only through a nested lambda (Example 6,
  f7) or an implicit `this` capture, and diagnoses a constant whose use
  is not an odr-use (it captures nothing);
  `p10-contract-only-capture-kiln.cpp` has no oracle,
  `p10-contract-only-capture.cpp` (the rest of Example 6) is compared
  with GCC.
- [dcl.contract.func]/7 in templates: GCC checks a friend
  redeclaration without a seq only when the class is instantiated, never
  checks a non-dependent friend *definition* (`h`); kiln checks every
  non-dependent case on the definition, once for the pattern
  (`p7-template-definition.cpp`, no oracle). A friend whose parameter
  type is dependent is checked by both on each instantiation of its
  class, a friend definition included (`p7-friend-dependent.cpp`,
  `oracle: gcc`; WP-781).
- [expr.prim.splice]/2.1.4 in a contract predicate: GCC 16.1 says "use
  of local variable with automatic storage from containing function in
  a splice expression" for a splice of a local across a lambda in a
  predicate as anywhere else; kiln's diagnostic is the same rule
  (spec/reflection.md §5).
- A violation in an explicit specialization of a member of a class
  template names the specialization as clang 22's
  `__PRETTY_FUNCTION__` does: `int C<long>::m(long) [T = long]` (the
  specialization's own parameter types, with clang's bracket for the
  enclosing class's arguments); GCC prints
  `int C<T>::m(T) [with T = long int]`
  (`basic.contract.eval/run-site-name-explicit-spec.cpp`,
  `dcl.fct.def.general/predefined-member-explicit-spec.cpp` compared
  with clang). The name comes from sema's `predefined_function_names`
  (`Sema::function_pattern` stops at a member explicit
  specialization), shared with `__PRETTY_FUNCTION__`.

Gaps (follow-ups):

- None known. The per-assertion semantic is not required (§6.1); the
  dependent friend redeclaration and a local named across a lambda by
  `^^` or a splice were closed by WP-781 (§5, spec/reflection.md §5).

Decisions:

- **Virtual functions (WP-755).** The DIS (P2900R14 as balloted, whose
  revision 14 "made ill-formed pre and post on virtual functions,
  again") says in [dcl.contract.func]/6: "A virtual function
  ([class.virtual]), a deleted function ([dcl.fct.def.delete]), or a
  function defaulted on its first declaration ([dcl.fct.def.default])
  shall not have a function-contract-specifier-seq." kiln keeps
  `sema_contract_virtual`, now on the wording rather than on GCC (which
  agrees; `virtual.cpp`, `oracle: gcc`). The working draft at eel.is no
  longer has the virtual clause: P3097 (contracts on virtual functions)
  was adopted for C++29; implementing it is a follow-up behind a
  language-mode check, not a C++26 change.
- **P3097 (contracts on virtual functions) is not implemented
  (WP-765).** It is C++29 work and not in the Croydon DIS, which kiln's
  C++26 mode targets. It removes "A virtual function" from
  [dcl.contract.func]/6 and, as the paper proposes, checks on a
  virtual function call both the statically chosen function's and the
  final overrider's seqs (the caller-facing and callee-facing
  contracts; an overrider's seq is independent of the overridden
  one's). Implementing it
  needs a language mode after C++26 (kiln has none yet), a gate on
  `sema_contract_virtual` keyed on it, the overriding rules in
  `contracts.rs` and the caller-side evaluation in codegen and the Oven
  (§6.3 evaluates on the callee side only). Until then a seq on a
  virtual function is `sema_contract_virtual` in every mode.
- **Coroutines (WP-755).** The DIS permits a seq on a coroutine (only
  the postcondition-parameter rule, [dcl.fct.def.coroutine]/6, applies).
  The postconditions are evaluated when the coroutine first returns to
  its caller, with the result binding denoting the return object, the
  prvalue result object initialised by `get_return_object()`
  ([dcl.contract.res]/1, [dcl.fct.def.coroutine]/7, P2900R14 §3.5.2),
  never on a resume (§6.2); GCC 16.1 agrees
  (`run-coroutine-post-*.cpp`, `oracle: gcc`). A coroutine is never
  constant-evaluated, so the Oven has no coroutine case.
- **Explicit specializations (WP-755).** [temp.expl.spec]/12 (P2900R14
  §3.4.7): an explicit specialization has its own seq or none; the
  template's does not apply. kiln's redeclaration chain of an explicit
  specialization starts at the implicit declaration deduction or class
  instantiation made, so the contract rules start at the first
  *written* declaration (`Ast::contract_first`).
- **A member named through a lambda's captured `this` in a
  constructor's precondition (WP-1485).** kiln rejects
  `C() pre([this] { return m > 0; }())`; GCC 16.1 accepts it. The
  working draft decides it in two steps. (a) [expr.prim.id.general]/2:
  an id-expression that denotes a non-static member of the current
  class, potentially evaluated, "is transformed into a class member
  access expression using `(*this)` as the object expression. If this
  transformation occurs in the predicate of a precondition assertion of
  a constructor of X or a postcondition assertion of a destructor of
  X, the expression is ill-formed." (b) [expr.prim.lambda.closure]: the
  lambda's compound-statement yields the body of the function call
  operator, "but for purposes of name lookup, determining the type and
  value of `this` and transforming id-expressions referring to
  non-static class members into class member access expressions using
  `(*this)`, the compound-statement is considered in the context of the
  lambda-expression". The lambda-expression is part of the predicate,
  so the transformation of `m` is considered to occur in the
  predicate, with X the constructor's class (the current class of the
  lambda's body is the enclosing class, [expr.prim.this]). Nothing in
  either paragraph limits (a) to id-expressions written directly in the
  predicate, and the rule's purpose (a precondition must not read
  members of an object whose lifetime has not begun without saying
  `this->` explicitly) applies equally to a lambda called there. An
  explicit `this->m` in the lambda is fine, as in the predicate itself
  (`expr.prim.id/contract-implicit-this-kiln.cpp`, no oracle).
- **Error recovery.** The postcondition-parameter const rule does not
  invalidate the parameter: a body that uses it is still analysed and a
  constant evaluation under `ignore` does not report a spurious
  "control reached end of constexpr function"
  (`ignore-error-recovery.cpp`, `oracle: gcc`).
- **libc++.** kiln's resource `<contracts>` and weak default handler
  (§6.3).

## 10. Tests

- `tests/conformance/dcl.contract.func/`: declarations, placement and
  late parsing (`declarations.cpp`), attributes, redeclarations
  (`p4-*`), deleted/defaulted (`p6-*`), virtual, the postcondition
  parameter rule (`p7-*`), predicate conversion, `run-ignore.cpp`, and
  the dump goldens `dump-function.cpp`, `dump-lambda-template.cpp`;
  `p4-explicit-spec.cpp`, `p7-friend-redecl.cpp`,
  `coroutine-post-param.cpp` (WP-755); `p7-template-definition.cpp`
  (WP-765); `p7-friend-dependent.cpp` (WP-781, `oracle: gcc`).
- `tests/conformance/expr.reflect/p7-local-across-lambda.cpp` and
  `tests/conformance/expr.prim.splice/p2-local-across-lambda{,-run}.cpp`
  (WP-781): `^^` and splices of a local across a lambda, in and out of
  contract predicates, compared with GCC.
- `tests/conformance/expr.prim.splice/contract-constify*.cpp` (WP-765,
  P3598R0): a write through a splice, the const overload chosen through
  one (compile-fail and run, compared with GCC), and the object splice
  that stays modifiable (no oracle).
- `tests/conformance/expr.prim.lambda.closure/p10-contract-only-capture*.cpp`
  (WP-765): Example 6 compared with GCC, and the nested, `this`,
  template and non-odr-use cases without an oracle.
- `tests/conformance/dcl.contract.res/`: result names, `void`, deduced
  return types, a result name in `pre`, modifying the result.
- `tests/conformance/stmt.contract.assert/`: the statement, syntax,
  the keyword at `-fclang-compat=22` and before C++26, `run-ignore.cpp`,
  `dump-assert.cpp`, `contract-assert.cpp` (enforce, run).
- `tests/conformance/basic.contract/`: const-ness of parameters,
  locals, globals, `this` and in lambdas; the Oven under `ignore`,
  `enforce` and `observe`.
- `tests/conformance/cpp.predefined/contracts-macro*.cpp`:
  `__cpp_contracts`.
- `tests/conformance/basic.contract.eval/`: the Oven under each
  semantic, manifestly (`const-*`, `not-constant-*`) and tentatively
  (`tentative-*`, `not-manifest*`) constant-evaluated; and `run` tests
  compared with GCC 16.1: `run-observe.cpp` (kind, semantic, mode,
  comment, line; also under libc++, `run-observe-libcxx.cpp`),
  `run-enforce.cpp`, `run-quick-enforce.cpp` (replaced handlers and a
  terminate handler); without an oracle (GCC links its default from
  `-lstdc++exp`, or diverges): `run-evaluation-exception.cpp`,
  `run-default-handler.cpp`, `run-invoke-default.cpp`. WP-755:
  `run-coroutine-post-{observe,enforce,quick-enforce,ignore}.cpp` (on
  `Inputs/coroutine-post.h`; compared with GCC), `run-lambda-capture.cpp`,
  `run-explicit-spec.cpp` (no oracle), `ignore-error-recovery.cpp`;
  `run-site-name-explicit-spec.cpp` (WP-765, no oracle) and
  `dcl.fct.def.general/predefined-member-explicit-spec.cpp` (clang).
- `crates/kiln_codegen/tests/contracts.rs`: the IR shape (an `enforce`
  golden, `observe`'s detection modes, `quick_enforce`, no default
  handler when the stdlib ships one, no cost without contracts, the
  coroutine pre- and postcondition placement around `llvm.coro.end`);
  `crates/kiln_driver/src/args.rs` unit test `contract_evaluation_semantic`.
- `tests/stress/contracts-many.cpp`: 10,000 functions with `pre`, `post`
  and `contract_assert`; WP-706 measured 5.6 s and 48 MiB (debug kiln,
  `-fsyntax-only`) against 2.8 s and 39 MiB without the contracts,
  linear in the count.
- `tests/stress/contracts-constexpr-1e6.cpp`: a million constant-evaluated
  calls of a function with `pre` and `post`; the Oven budget pins
  bounded steps per call and no memory per call.
- `tests/stress/contracts-lambda-capture-1e5.cpp` (WP-755): the same
  with a capturing lambda in each predicate; the closures are reclaimed
  at once (Oven peak one closure, no allocations).
