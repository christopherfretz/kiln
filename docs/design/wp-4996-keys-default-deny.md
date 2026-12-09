# WP-4996 design: VarInit / ConstexprBody keys by default-deny proof rules

Reference tree: PR #1570 head 8ebb1c0e8834 (base d2753e5735f6). Line numbers are of that head, in
crates/kiln_sema/src/written_keys.rs unless a file is named.
Spec: spec/ast.md §18.14 (keys, 11640), §18.14.3 (key scopes, 12003), §18.14.11 (completeness account, 12570; the
VarInit/ConstexprBody text 12715-12800), §18.14.12 (attempt records, 13051).

## 1. Diagnosis

The first close accounting enumerated hazards and defaulted to "complete": every expression form nobody listed was
complete. `can_throw` (crates/kiln_sema/src/except.rs:461) alone has eleven consult points, and overload resolution
adds conversions, special members and non-selected candidates, none of which leaves a row. The rules below replace
it: a form is complete only when it is on a closed list.

A closed list of forms is not enough when a predicate under a form is open. Three shapes show it at this head:
 - a walk over a SUBSTITUTED type that looks for hazards (`type_fn_targs_exc_fixed`, 5155) cannot be closed. Sugar
   that carried `&U::f` (the qualifier of a member typedef, nested class or enumeration, an alias template-id) is
   not part of the canonical type, so the walk never meets the function whose specification was read;
 - a signature that may read the VALUE of a dependent static data member (`U::value`) consults that member's
   initializer, which is instantiated on demand and has a key of its own that nobody delegated to;
 - checking the SELECTED callee only (`is_declval_shaped`, 5518) says nothing when the callee name has a second
   overload: which one was selected is decided by their signatures.
Open arms at this head, all removed by §5: the default arm `_ => true` (5209), the dropped `Elaborated` qualifier
(5188), the own-`spec_info`-only `Record` arm (5206) and the argument arm `_ => {}` (5241) of that walk; the
`allow_addr_arg` value and address forms (4585-4612) and the flag's descent through qualifiers, alias underlying
types and nested arguments; literals and non-type parameters accepted for a parameter of any type (4572-4582);
`signature_is_inert` (4620) running on the member of the class specialization, where the class parameters are
already substituted and 4445 / 4682 accept the result unseen; rows without a function entity and the key's outcome
ignored at 5090; the member-call spellings of R2 (5301, 5325); the callee's lookup result never enumerated (5535);
a context chain that ends short of the translation unit accepted (4804).

## 2. Soundness model: default-deny proof rules over the key's own extent

A VarInit or ConstexprBody key is complete only if its whole initializer / body is built from forms on a closed
list, and each listed form carries a proof that every fact it consulted is one of:
 (a) a row or linked delegation of this key (existing machinery, region account §18.14.11);
 (b) written on the declaration of a row entity, with no substitution in between (`exc_spec_is_fixed`, §5);
 (c) a property of non-templated code and builtin types only (the boundary the older kinds already use).
Anything else, including every node kind added to kiln later, charges one miss. A VarInit/ConstexprBody key commits
only when its account is 0 (`finish_recorded_key`, 6465), so a charged key does not exist, and every reader
(`collect_var_init_delegation` 4326, `collect_constexpr_body_delegation` 4339) then charges its own miss.

Every predicate is a closed grammar: a list of accepted node kinds with the rule for each child (qualifier,
template name, template argument of every kind, function type parts), and `false` for every other kind, at every
level of recursion and at the depth limit. No predicate searches a tree for hazards. Concrete facts are read at
fixed positions that the written grammar determines; if the expected node is not there the answer is `false`.

Own extent, so that nothing falls between keys:
 - the pattern and concrete expression trees of the initializer / return expression;
 - every type written in those trees (explicit template arguments, cast targets): inert (§5);
 - the WRITTEN declaration of every overload candidate of an accepted call, selected or not: the member of the
   class template (or partial specialization) pattern at the end of the candidate's `instantiated_from` chain,
   where the class parameters and the candidate's own parameters are both still dependent. Class arguments are
   substituted into a candidate when the owner class is instantiated and explicit arguments when the call is
   resolved; neither commits a key (`close_deduction_key`, 2789: `DeductionClose::Succeeded => None`, 2814), so
   both belong to this key and both must evaluate nothing.
Outside the extent, relied on exactly as every existing kind relies on it:
 - P1: the rows that the selected specialization's own declaration produced live in specs() under it, and
   comparison takes the keys of every outcome together with the specialization rows in specs() (§18.14.12).
 - P2: a failed deduction is a Deduction key with its own account, reached by an attempt edge (`note_attempt_edge`,
   7291). A class specialization completed on the way is a substitution of its own: its partial selection is its
   PartialMatch key, its base clause its BaseClause key, and its member declarations (typedef types, declared
   function types, the set of member names) are instantiated with the class and are its rows in specs(). These
   keys prove nothing about them and hold them to the bar the base holds them to for every kind (§10).
 - L: P1 and P2 never cover a part of a declaration that is instantiated on demand: an exception specification, a
   variable's initializer (and a type deduced from it), a function body (and a return type deduced from it), a
   default argument, a default member initializer. An exception specification may be consulted only with the proof
   `exc_spec_is_fixed`. No listed form reaches any other on-demand part, and the grammars enforce it: no value of a
   variable is read, no call is evaluated, no placeholder type and no default argument is accepted.
To keep P2 small, a candidate's deduction may look into another class at exactly one place, the address argument
of §5, whose result is read back from the concrete type. Every other qualified name in a signature may depend on
the class parameters only: such a lookup happens once per class specialization and cannot fail softly.

Rejected alternative, recording what the evaluation consulted: `resolve_operand_exc_specs` (except.rs:384)
instantiates in real frames, where `written_key_owner_for` (8234) ends by design, and a warm path skips the consult.
Given up in stage 1 (they charge): every noexcept operand that is not a call of a fixed functor on scalar
arguments; every probe whose candidate has `decltype`, a default template argument, a value read, or a qualified
name that depends on the candidate's own parameters (member-type detection); evaluated calls.

## 3. Stage 1a: VarInit, the sizeof probe

`is_pure_dependent_value_expr` (3829) carries `closed: Option<usize>` (the key-scope index). With `None` behaviour
is that of the base. With `Some`, the `UnaryExprOrTypeTraitExpr` arm tries R1 after `is_pure_size_or_align_trait`
(4002) fails. `close_var_init_scope` (4355, called from templ/subst/decls.rs:594) adds one miss when the walk fails.

R1, `sizeof(CALL)` (`is_closed_r1_sizeof_probe`, 4833): pattern and concrete nodes are both `sizeof` with an
expression operand, and the concrete operand, after `ParenExpr`, is a `CallExpr` for which ALL hold (else `false`):
 1. The callee is a direct `DeclRefExpr` to a function `F`. `F` is a static non-template member function `M`, or
    an implicit instantiation (not an explicit specialization) of a static member function template `M`. `ctx(M)`
    is the class `C` that owns the variable. A row of this scope has `entity == F`, without ADL or using-directive
    data. The pattern callee has no qualifier, or a qualifier that names `C`.
 2. Candidate set = every member of `C` with `M`'s name. Each is a static member function or static member
    function template (anything else, including a using-declaration: `false`), and its written declaration passes
    `signature_is_inert` (§5). The row's routes, if recorded, name exactly this set; the declarations of a pattern
    `UnresolvedLookupExpr` are all members of the pattern class with that name.
 3. Every explicit template argument written on the pattern callee is a type and passes `inert_type`.
 4. Every concrete argument is a literal (integer, bool, character, floating, `nullptr`), optionally inside one
    `static_cast` with an `is_safe_builtin_cast` (95) kind whose written type is inert, under `ParenExpr` and
    implicit casts of such kinds; the pattern argument has the same shape. The type of the literal, and of the
    `static_cast` if present, is arithmetic, `nullptr_t`, or a pointer to arithmetic or void
    (`is_r2_scalar_arg_type`, 5460), so no candidate's viability asks a class for its bases or conversions. No
    `CXXDefaultArgExpr`: the argument count equals `F`'s parameter count (at least that if `F` has an ellipsis).
 5. Every concrete parameter type of `F`, reference-stripped and canonical, is not a record. The call's canonical
    type is not a reference and passes `type_has_fixed_layout` (3742).
 6. Address-probe parameters (§5): if `M` has one, `addr_sites_proved(F)`; for every other candidate that has
    one, `failed_candidate_proved`.
Proof: selection among candidates with scalar arguments and pointer / non-record parameters uses builtin
conversions only (c). The written signatures evaluate nothing and, apart from the address argument, look up
nothing that depends on the explicit arguments; what they name is recorded by the `F` row, by P1 and by P2. The
address argument's lookup result is read from the concrete type and its target is fixed (b). The result is
`sizeof` of a fixed-layout type.

Consumer result, read from llvm/Support/FormatVariadicDetails.h: `has_FormatProvider<T>::value =
(sizeof(test<llvm::format_provider<Decayed>>(nullptr)) == 1)` with `template <typename U> static char
test(SameType<Signature_format, &U::format> *)`, `template <typename U> static double test(...)`,
`Decayed = std::decay_t<T>`, `Signature_format = void (*)(const Decayed &, llvm::raw_ostream &, StringRef)` and
`template <typename T, T> struct SameType;`. The explicit argument is a class template-id over a member typedef of
an alias template-id whose pattern is `typename decay<_Tp>::type`: inert, class parameters only. Candidate 1 has
one address-probe parameter: its first argument is a typedef of a pointer to a function type with inert
parameters (the `Function` arm of `inert_type` is required), its second is `&U::format` for a non-type parameter
of the first parameter's type. Candidate 2 has no parameters. With a provider, the selected parameter is
canonically a pointer to `SameType<void (*)(const X &, raw_ostream &, StringRef), &format_provider<X>::format>`,
and `format` is the only member of that name, a plain static function without an exception specification declared
in the selected (partial or explicit) specialization itself. Without one, candidate 1 fails with a Deduction key
whose row for `U::format` has no entity. Both cases stay complete, and `uses_format_provider<T>`'s base-clause key
links the VarInit key (`add_dependent_value_misses`, 6570). `has_StreamOperator` (`enable_if_t`, `decltype`) charges.

## 4. Stage 1b: ConstexprBody, noexcept of a fixed functor call

Body shape (`close_constexpr_body_scope`, 4379; `single_return_operand`, 4400): pattern and concrete bodies are a
`CompoundStmt` with exactly one statement, a `ReturnStmt` with an operand; anything else is a miss. The return
expression is checked with the paired walk (`closed = Some(ks)`); a `DeclRefExpr` to a `ParmVar` is `false` (3972).
The `CXXNoexceptExpr` arm applies R2.

R2, `noexcept(E)` (`is_closed_r2_noexcept_functor_call`, 5276): after `ParenExpr`,
 1. the concrete operand is a `CXXOperatorCallExpr` for `operator()` and the pattern operand is a `CallExpr` whose
    callee is the object expression. A member-call spelling (`.operator()(...)`) on either side is `false`: its
    member name and qualifier are written parts no predicate examines. The selected function `f` is a non-template,
    non-static member function named `operator()`; a row of this scope has `entity == f`.
 2. The object expression, under `ParenExpr` and `NoOp` casts only, is declval-shaped. Its type, reference- and
    cv-stripped, is a record `R` that is non-templated (§5); `ctx(f)` is `R`; every member of `R` named
    `operator()` is a plain non-static member function (no template, no using-declaration).
 3. `f` has no ellipsis and as many parameters as there are arguments. Every argument, paired with its pattern
    (one pack expansion allowed), is declval-shaped or a literal, under `ParenExpr` and implicit casts with
    `is_safe_builtin_cast` only, and at every level its type, reference- and cv-stripped, is arithmetic,
    `nullptr_t`, or a pointer to arithmetic or void.
 4. The call's own type is a reference or a non-class type (no temporary, no destructor).
 5. `exc_spec_is_fixed` holds for `f` and for every declval-shaped callee. No other node kind occurs under the
    operand: each walker above ends in `false`.
Declval-shaped (`is_declval_shaped`, 5518): a `CallExpr` with zero arguments on both sides, and
 - pattern callee: an `UnresolvedLookupExpr` with no qualifier or a namespace-only qualifier, EVERY declaration in
   whose lookup result (`Ast::unresolved_decls`) is a redeclaration of one function template `G`; or a `DeclRefExpr`
   (the call was not dependent). A second template, a non-template function or any other declaration in the
   result: `false`. With zero arguments ADL has no associated entities and adds nothing;
 - concrete callee: a direct `DeclRefExpr` to `g`, an implicit instantiation of `G` (not an explicit
   specialization); `G` is declared at namespace scope; `g` has exactly one template argument `X`, a type, no
   function parameters and no ellipsis; the pattern's explicit argument passes `inert_type`;
 - the call's canonical type and value category equal `X&&` after reference collapsing; `exc_spec_is_fixed(g)`.
`G`'s signature is deliberately not required to be inert: libstdc++ declares `auto declval() noexcept ->
decltype(__declval<_Tp>(0))`. With one template in the set nothing is selected. Substituting its declaration can
only succeed or make the body ill-formed, and then no key commits; on success the operand reads two facts from
`g`: its exception specification (fixed, b) and the call's type (checked to be a function of `X` alone).
The functor needs no such rule: `R` is non-templated, so its `operator()` set, its inherited conversion functions
(surrogate candidates) and every conversion from a scalar argument are (c), and a selected surrogate is not an
`operator()` call (rule 1).
Proof for R2: `can_throw` on this tree reads exactly the callee types of the listed calls (except.rs:493-500; no
other arm can fire because no other node kind is present); those specifications are fixed (b); `R` and the scalar
argument types come from the key's template arguments through inert types.

Consumer result, read from libstdc++ 14 `<type_traits>`: `__call_is_nt<_Fn, _Args...>(__invoke_other)` is `return
noexcept(std::declval<_Fn>()(std::declval<_Args>()...));`. `std::declval` is one template (a declaration and a
definition), declared `noexcept`; `hash<int>` is an explicit specialization declaring one `size_t operator()(int)
const noexcept`. `__call_is_nothrow<const hash<int>&, const int&>` stays complete through the linked key. The four
member-pointer overloads (`.*`, a local `using`), lambdas, function pointers and templated functors charge.

## 5. Shared predicates (closed grammars)

`written(d)`: follow `instantiated_from` from `d` (for a member template: the template and its templated function)
to the end, at most 8 steps; a longer chain is `false`. `own` is the set of template parameters of the candidate
itself (by declaration; a canonical parameter by depth); it is empty for types written in an initializer or body.
`inert_type` carries `own` and a flag `q`, set once the walk is inside a qualifier.

`inert_type(t)` (4437; the `allow_addr_arg` parameter is removed from the whole family), by `TypeView`:
 - `Invalid`, an error type, depth over 32: false.
 - not instantiation-dependent: true (resolved when the template was defined; the same for every key).
 - `TemplateTypeParm`, `CanonTemplateTypeParm`: false if `q` and the parameter is in `own`; else true.
 - `Pointer`, `LValueRef`, `RValueRef`, `Paren`, `ExtQual`, `PackExpansion`: the inner type.
 - `Typedef`, `Using`: the underlying type. `SubstTemplateTypeParm`: the replacement.
 - `Elaborated`: `inert_nns` of the qualifier if present, and the named type.
 - `DependentName`: `inert_nns` of the qualifier.
 - `TemplateSpecialization`: `inert_template_id`; if it is an alias, the underlying type is present and inert.
 - `Function`: the return type and every parameter type are inert, and the exception specification is `None`,
   `BasicNoexcept`, `Nothrow`, `DynamicNone` or `NothrowAttr` (no expression).
 - every other kind: false. That includes a dependent `Record` or `Enum`, `InjectedClassName`, `MemberPointer`,
   every array kind (a bound is an expression), `Decltype`, `DependentDecltype`, `TypeOf`, `UnaryTransform`, `Auto`,
   `DeducedTemplateSpecialization`, `DependentTemplateSpecialization`, `PackIndexing`, `Attributed`, `Splice`.
`inert_nns(n)` (4522) sets `q`. `Global`: true. `Namespace`, `NamespaceAlias`: the prefix, if any. `Type`: the
prefix, if any, and `inert_type` of the type. `Identifier`: a prefix is present and inert. `Splice`: false.
`inert_template_id(name, args)` (4479, 4543, 4550). Name: `Template(d)` with `d` a class template or alias
template whose head has no constraint; `Qualified`: `inert_nns` and the underlying name; else false. Every default
argument of `d` is not instantiation-dependent (a dependent default is a lookup the template-id does not show);
an alias template's pattern type is inert. Each argument is matched to its parameter by position (a trailing
parameter pack takes the rest; no parameter: false):
 - `Type`: the parameter is a type parameter and the type is inert. `Pack`: each element by this list.
 - `Expr`, `Profile` (its expression; none: false): the parameter is a non-type parameter whose declared type is
   not dependent and not a class type, and the expression passes `inert_value_expr`.
 - `Value`: its type is not dependent (converted when the template was defined).
 - `Template`, `TemplateExpansion`, `Null`: false.
`inert_value_expr(e)` (4568), after `ParenExpr`: an integer, bool, character, floating or `nullptr` literal; or a
`DeclRefExpr` to a non-type template parameter that is not a pack and whose declared type is not dependent and not
a class type. Everything else is false: a qualified or dependent-scope name (the value of a static data member, an
enumerator, a variable template), `&`, `sizeof`, `noexcept`, a call, an operator, a cast. A non-dependent constant
that kiln keeps as an expression is a miss in stage 1. No candidate, selected or failed, may read a value.

`signature_is_inert(W)` (4620), on a written declaration `W`:
 - `W` is a static member function, or a static member function template whose parameters are all type parameters
   (packs allowed) without defaults or constraints; no requires-clause.
 - no function default argument; the declared exception specification has no expression (as for `Function`).
 - the return type has no placeholder and is inert.
 - each parameter type is one of (a function parameter pack is none of them):
   (i) not instantiation-dependent and, reference-stripped, not a record;
   (ii) inert as a whole and, after stripping references, cv, `Paren` and sugar, a `Pointer`;
   (iii) an address-probe parameter.
Address-probe parameter: after `Paren` and cv, a `Pointer` to (after cv and an `Elaborated` with a namespace-only
qualifier) a `TemplateSpecialization` of a class template `S` (not an alias) that passes `inert_template_id`
except that one or more arguments are address arguments. An address argument at index `j`:
 - is a `UnaryOperator` `&` whose operand, without parentheses, is a `DependentScopeDeclRefExpr` without template
   arguments whose qualifier is exactly one type parameter `P` in `own`, not a pack;
 - `S`'s parameter `j` is a non-type parameter, not a pack, whose declared type is a non-dependent pointer to
   function, or is `S`'s own type parameter `i < j` where argument `i` is inert and, through sugar and `Paren`, a
   `Pointer` to `Function`.
The address form is accepted nowhere else: not in a qualifier, an alias template-id, a nested argument, a return
type, a default argument or an explicit argument. The function is known only after substitution, and a walk over
the substituted type cannot be closed (§1); at this one position the canonical concrete type must still contain
the converted argument, so it is read there and nothing is searched.
`addr_sites_proved(F)` (replaces 5155-5270): for each address-probe parameter `i` of `written(M)` and each address
index `j`: the canonical type of `F`'s parameter `i` is `Pointer` to `Record(d)`; `spec_info(d)` names `S`; its
canonical argument `j` is a `Value` whose constant is a pointer to a function `f` with no offset; `K`, the
canonical argument of `F` for `P`, is a record; and `addr_target_is_fixed(f, K)`. Any other shape: false.
`addr_target_is_fixed(f, K)`: `ctx(f)` is `K` (a direct member, so no base clause took part in the lookup), and
every member of `K` with `f`'s name, `f` included, is a member function that is not a template or a
specialization of one, has no trailing requires-clause on itself or its pattern chain, has no placeholder in its
written return type (`TypeFlags::UNDEDUCED`, or `Auto` on the instantiated type), and passes `exc_spec_is_fixed`.
A using-declaration, a function template, a variable or anything else of that name: false. Proof: the overload set
of `&K::id` is `K`'s own plain functions; resolving it against the target compares declared function types
(`K`'s declarations, P2) and reads exception specifications (b); nothing is deduced, checked for satisfaction or
instantiated on demand (L).
`failed_candidate_proved(ks, cand)` (replaces 5090), for a non-selected candidate with an address-probe parameter:
the scope has at least one delegation of kind `Deduction` for `cand`; EVERY such delegation resolves to a committed
key with a numeric account and outcome `Failed` or `Rejected`; and in every row of each key, every declaration in
`entity`, `found` and the routes is a class, enumeration, typedef, alias or class / alias template declaration, or
a member function with `addr_target_is_fixed(f, K)` where `K` is the record the key's arguments give for `P` (no
record: false). A row without a declaration (the name was not found) passes; any other declaration kind is false.
A candidate with an address-probe parameter that was neither selected nor failed this way: false.

`exc_spec_is_fixed(f)` (4719, unchanged): `f` is a function, not a constructor or destructor, not implicit, not
defaulted. On `f` and every redeclaration along its pattern chain, a template pattern or member of one declares
`None`, `Nothrow`, `DynamicNone`, `NothrowAttr` or `BasicNoexcept`; a non-templated declaration may also have a
non-dependent `NoexceptExpr`. `f`'s resolved specification is not `Deferred` or `DependentNoexcept`. A chain longer
than 32 or a missing type: false.
Non-templated record (4799): its definition and every enclosing context up to the translation unit have no
`DEPENDENT_CTX`, no `instantiated_from`, `spec_info` absent or `ExplicitSpecialization`, and none is a function or
a closure type. A chain that ends anywhere but at the translation unit: false.

## 6. Key identity

Unchanged (`var_init_key_identity_with_pattern` 4237, `constexpr_body_key_identity` 4284), with every fail-closed
case of this head: explicit specializations, dependent arguments, a parent selected through a partial whose
PartialMatch key has a miss (3337), a parent that is a specialization of a member class template, nesting deeper
than one non-template level (5586), member function / variable templates of class template specializations, and
variable templates with any partial specialization. Nothing beyond `(kind, template, args, extra)` is serialized;
an absent key is a miss; only account-0 keys commit, so a carried key is complete by construction.

## 7. Keep / delete / rewrite

Keep: both `SubstKind`s, RegionPart 11/12, the region notes, scope opening, both identity functions, both
`collect_*_delegation`, the delegation linking (6570, 3444, 3267, 3288), the withhold-unless-0 rule, the carry
code, R1 conditions 1-3 and 5, R2 conditions 2-5, `is_r2_argument` (5478), `pair_r2_pattern_args` (5416),
`exc_spec_is_fixed`.
Delete: `type_fn_targs_exc_fixed`, `arg_list_fn_targs_exc_fixed`, `const_val_fns_exc_fixed` (5155-5270);
`failed_deduction_allows_addr_arg` (5090); the `allow_addr_arg` parameter and its arms (4585-4612); the member-call
arms of R2 (5301, 5325).
Rewrite: `signature_is_inert` on written declarations with the three parameter shapes; `inert_type` with `own`,
`q` and the `Function` arm; `inert_template_id` with parameter correspondence; `inert_value_expr`; the scalar type
test in `is_r1_literal_arg` (5117); the one-template test in `is_declval_shaped`; the last return of the
non-templated record walk. No serialized state is added; format numbers do not move.
Spec: §18.14.11 (12728-12800) lists R1, R2 and every predicate of §5 normatively as closed grammars, states P1,
P2 and L, and replaces "function-valued declaration template argument reachable in" by the address-probe rule.

## 8. Tests (tests/conformance/written_refs, `-fkiln-written-ref-keys`; every repro valid on clang 19 and 22)

Must charge (base-clause key `unaccounted != 0`, no var-init / constexpr-body key in the dump); the existing
charging files stay:
 - address argument off position: `typename SameType<Sig, &U::f>::type *`, `::N *`, `::E *`; an alias template
   `SameA<Sig, &U::f> *` whose pattern drops it; `Box<typename SameType<Sig, &U::f>::type> *`; in the return
   type; qualified by `Prov<T>` instead of `U`.
 - address target not fixed, as the selected and as the failing candidate: `f` with a dependent specification; a
   deduced return type; a member function template; a plain function overloaded with a template; a static data
   member with a deduced type; `f` inherited from a base chosen by a dependent condition.
 - value reads: `EI<U::value, int>::type *` with `Prov<T>::value = noexcept(probe(declval<T>()))` and with the
   constructor-template chain; the same in the failing candidate (`EI<!U::value, int>`); an enumerator; `sizeof(U)`;
   C++20: literal `0` for a parameter of type `U` with a constexpr converting constructor; a class-type non-type
   parameter with a constexpr conversion function used as a `bool` argument.
 - class parameters: a non-template candidate `test(typename CondT<noexcept(W<T>()), int *, int>::type)`; the same
   through a member typedef of the owner class.
 - names that depend on the candidate's parameters: `typename U::enabler::type *`, `typename X<U>::type *`,
   `decay_t<U> *`; `Box<U> *` where `Box` has the default argument `typename T::tag`.
 - candidate shape: default template argument; non-type template parameter; `auto` return type; function
   parameter pack; `noexcept(expr)` on the candidate; `decltype` in a parameter; a class-type parameter; the
   argument `static_cast<D<T> *>(nullptr)` against `test(B<T> *)`; an explicitly specialized selected template.
 - R2: two `g` templates selected by `EI<noexcept(W<T>()), T &&>` / `EI<!noexcept(W<T>()), T &&>`; the same with
   `P<T>::value`; the two templates in different namespaces joined by using-declarations; `g` with a defaulted
   function parameter; a two-template name as an argument (`h<T>()`); `declval<F>().operator()(...)`; a template
   `operator()`; a using-declared `operator()`; `operator()` only in a base.
Must be complete (`unaccounted=0` with a linked var-init / constexpr-body delegation):
 - the `has_FormatProvider` / `uses_format_provider` reduction with `Sig` a member typedef of a function pointer
   over `decay_t<T>`: a provider chosen by partial specialization, one by explicit specialization, one whose class
   has a second plain `format` overload, a `noexcept` target with a plain `noexcept` `f`; the missing-provider
   case with its attempt-edge delegation;
 - the `__call_is_nt` reduction with a libstdc++-shaped `declval` (`auto dv() noexcept ->
   decltype(declval_<T>(0))` over two `declval_` overloads) and with a single `template <class T> auto g() noexcept
   -> T &&;`; functors with and without `noexcept`; zero and two scalar arguments;
 - warm paths: the traits read twice, and read after `test<...>` was formed by an unrelated use.
Boundary, complete by P2 and pinned so that a change of the boundary is visible:
 - `char test(typename Prov<T>::sel *)` against `double test(...)` with the argument `static_cast<int *>(nullptr)`,
   where `Prov<T>::sel` is a member typedef computed from `noexcept(W<T>())`: a declaration of `Prov<T>`, read
   through class parameters only.
Carry and sweeps: unchanged (PCH and module interface; `KILN_VERIFY_WRITTEN_REFS` on the suite and the census
corpus). Against this head no census count may rise, the `uses_format_provider` leaf family and the fixed-functor
`std::__call_is_nothrow` instances must not grow, and var-init / constexpr-body key counts may only fall. Dump the
target keys from the real headers.

## 9. Riskiest points

1. P2. A member typedef (or base clause) of another class that hides an evaluation changes a probe's value with
   no row of this key. These keys treat it as that class's declaration, at the base's bar (§10). Without P2 no
   probe that names a library typedef can be proven: `Decayed = std::decay_t<T>` alone would cost every
   `uses_format_provider` key. The boundary test pins it; raising the bar belongs with §10.
2. Written declarations. If kiln cannot reach the pattern member of a candidate, or represents the owner's member
   typedef of a function pointer in a way the `Typedef` / `Function` arms do not meet, the positive reductions
   charge. That is the safe direction; check the real-header dump first.
3. Positional reads (`addr_sites_proved`, parameter correspondence in `inert_template_id`): when the expected node
   is not at the position, deny; never fall back to a search.
4. `closed = None` must leave the older kinds unchanged: the census for kinds other than base-clause may not move.
   A later widening needs a written (a)/(b)/(c) proof, a closed grammar per predicate and a charging test per consult.

## 10. Outside this package (WP-5018)

The constant-evaluation hook of the older kinds skips `RequiresExpr`, `CXXNoexceptExpr`, `UnaryExprOrTypeTraitExpr`
and `ExpressionTraitExpr` operands without charging (`note_key_constexpr_eval`, 3444). `template <class T, bool B =
noexcept(W<T>())> struct X : IC<bool, B> {};` gives a complete DefaultArg key for two `T` whose values differ
through a constructor template; BaseClause, Alias and NttpType arguments behave the same by reading. Member
declarations of a class specialization have rows in specs() and no account. P2 inherits exactly this bar, so the
decision whether the older kinds are raised to the bar of §2 also decides risk 1 of §9.

## 11. Stage 2 (each item only with its own proof, closed grammar and charging tests)

Qualified names that depend on the candidate's own parameters (member-type detection), with the found member read
back from the concrete type; address arguments at other positions and member pointers; value reads of variables
with a committed VarInit key, by delegation; `decltype` operands in signatures; arguments of class type; functors
that are template instantiations with fixed member specifications; evaluated calls with committed ConstexprBody
keys; a recorder inside `can_throw` before any construct, temporary, new or delete form is admitted.
