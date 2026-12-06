# spec: kiln_ast — the typed AST, templates, constant values, dump format

Status: **design** (WP-040). Normative for M2 where marked; sections marked
*(M3+)* fix representation decisions now and are implemented later.
Companion: `spec/types.md` (types, `TypeContext`, type printing).
Consumers: kiln_parse/kiln_sema (build), kiln_oven (reads, via
`SemaBridge`), kiln_codegen (reads), the harness (dump goldens).

## 1. Principles
1. **Index arenas, no pointer graph.** Every node lives in a `Vec` and is
   named by a 4-byte `NonZeroU32` id. No `Rc`, no lifetimes in node types,
   `#![forbid(unsafe_code)]`. Ids are TU-local.
2. **Append-only, write-once.** Nodes are never removed and, apart from the
   short list of late-bound slots in §2.4, never modified after creation.
   Ids handed out stay valid and mean the same thing for the whole TU, so
   the Oven and codegen may cache by id across evaluations.
3. **One semantic tree.** The AST is the sema output: every expression
   carries its type and value category and every conversion is explicit.
   There is no separate syntax tree (the parser drives sema directly, as
   clang). Syntactic forms that sema rewrites keep only what diagnostics,
   reflection and the dump need (§5.6).
4. **Compact fixed-size headers + side arenas.** Hot fields (kind, type,
   value category, two operands) are inline; anything larger or rarer is
   in a per-kind side record or a sparse "cold" map keyed by id.
5. **clang's model, kiln's encoding.** Node classes, children order and
   conversion kinds follow clang 19 so its AST is a usable oracle
  (ast-dump.md §6);
   the storage is ours.

## 2. Ownership and ids
### 2.1 Ids
```rust
pub struct DeclId(NonZeroU32);   pub struct ExprId(NonZeroU32);
pub struct StmtId(NonZeroU32);   pub struct AttrId(NonZeroU32);
pub struct ListId(NonZeroU32);   // immutable list of u32 ids in `lists`
pub struct ConstValueId(NonZeroU32); pub struct ReflectionId(NonZeroU32);
pub struct StringLitId(NonZeroU32);  // bytes of a string literal (`strings` pool)
// from types.md: TypeId, QualType, TemplateNameId, NnsId, ArgListId, ProfileId
```
`Option<XId>` is 4 bytes. Index 0 of each arena is a dummy. An id
type per arena makes mixing arenas a type error. Capacity is 2^32 − 1 per
arena; exhaustion is a fatal diagnostic, not a panic.

### 2.2 The `Ast`
```rust
pub struct Ast {
    pub types: TypeContext,        // spec/types.md
    pub decls: DeclArena,          // §4: headers + per-kind payloads + cold maps
    pub exprs: ExprArena,          // §5
    pub stmts: StmtArena,          // §6
    pub attrs: AttrArena,          // §7
    pub lists: IdLists,            // ListId -> &[u32]; (start: u32, len: u32) spans into one Vec<u32>
    pub strings: StringPool,       // literal bytes (code units, encoding-tagged)
    pub lookup: LookupTables,      // §4.3
    pub redecls: RedeclTable,      // §4.4
    pub templates: TemplateTables, // §8
    pub consts: ConstStore,        // §9
    pub reflections: ReflectionTable, // §10 (M6)
    pub layouts: LayoutCache,      // spec/types.md §11
    pub written_refs: WrittenRefs, // §18, opt-in (off by default)
    pub tu: DeclId,                // the TranslationUnitDecl
    symbols: Arc<kiln_lex::Interner>,
}
```
`Ast` is created by sema at TU start, owned by `kiln_sema::Sema` while
parsing, then moved to codegen. Sema is single-threaded per TU (§13 Q8):
one thread builds the tree. `Ast: Send + Sync` (a compile-time assertion
beside the struct, as `SourceManager`'s, WP-2321): a finished tree can be
moved, and read through `&Ast` from several threads at once (a tooling
client's host-call handler that reads another unit's tree, spec/host-calls.md
§3): every field is `Sync` (a cache is behind a lock or an atomic).

### 2.3 Memory accounting
Every arena implements `HeapSize { fn heap_bytes(&self) -> MemReport }`
(rows: name, count, live bytes, reserved bytes). `Ast::memory()`
aggregates; `-fconstexpr-report` and the bench record it per TU next to
the Oven counters (spec/bench.md). Size assertions (`size_of`) for every
header type are unit tests (§14), so a field addition that grows a header
fails CI rather than silently costing memory.

The per-instantiation node meter (`Ast::node_live_bytes`, read at every
instantiation frame push and pop) must not allocate. The decl, expr and
stmt arenas therefore list their vectors as `kiln_ast::VecDims`, which
holds a static name, length, capacity and element size and has
`live_bytes()` and `row() -> MemRow`. A `MemRow` and its `String` name
are built only for the report (WP-116: the meter was allocating about 1M
`String`s on `templates_wide`, roughly 9% of its instruction count, once
LLVM stopped eliding them). The annotation, attribute, redeclaration and
lookup arenas sum the same `VecDims` and, for their maps,
`mem::map_live_bytes` / `ColdMap::live_bytes`, so the meter builds no
`MemRow` there either (WP-645: about eight allocations per push or pop
before); their `heap_bytes` rows report the same numbers.

### 2.4 Mutation discipline
After a node is created its header and side record are immutable, except:

| slot | written | by |
|---|---|---|
| `FunctionData.body` | once (definition parsed or instantiated) | sema |
| `VarData.init`, `VarData.eval` | init once; eval state machine §9.2 | sema / Oven via bridge |
| `RecordData` definition data, `members` | while the class is being defined; frozen at `}` (except `define_aggregate`, §10, and the row below) | sema |
| `DeclArena::completed_records` | append-only: each class definition at its `}` (`complete_definition`; instantiations included), read as the layout dump's order (spec/abi.md §8.4; WP-324) | sema via builder |
| `DeclArena::top_level_ends` | append-only: (last member of the TU's member list, class-completion epoch) at the end of each top-level declaration of the TU (`end_top_level_decl`, called by the parser); a TU member belongs to the first end at or after it in the list, the classes complete to codegen there (spec/codegen.md §7z; WP-492) | parser |
| `RecordData.members.last` of a complete class | append-only: implicit special members and inheriting constructors, declared lazily (`append_implicit_member`, spec/sema-class.md §4.1) | sema |
| `VarData` `nrvo` bit | once, at the variable's scope exit (`set_nrvo`) | sema |
| `VarSpec` `init_style` `Call` | once, with the `CXXConstructExpr` of a default-initialized class variable (WP-067b; part of `VarSpec::LATE`, ORed in from `C` only) | sema |
| `VarSpec` `init_style` `ParenList` | once, over `Call`, when a parenthesized initializer turns out to initialize an aggregate (P0960; WP-067b) | sema |
| `ReturnStmt` NRVO candidate (`b`) | cleared once at the end of the function body when its variable is not `nrvo` (`clear_return_nrvo`, clang `computeNRVO`; WP-067b) | sema |
| cold `ctor_inits` of a constructor | once, with the body (`set_ctor_inits`; implicit initializers included) | sema |
| cold `init_fp` of a constructor, field or parameter | once, when its mem-initializers, default member initializer or default argument are parsed (the FP pragma state there, when not the command line's; read by `Ast::init_fp`, WP-1904, and for a parameter by `Ast::default_arg_fp`, an instantiated parameter getting its pattern's at substitution, WP-1919) | sema |
| cold `overrides` of a method, `friends` of a class | once (`set_overrides` at the declaration, `set_friends` at `}`) | sema |
| `LetData.value` (`LifetimeExtendedTemporary`) | once | Oven via bridge |
| `FnSpec::deleted` | once, at `}` (`= default` members found deleted; part of `FnSpec::LATE`) | sema |
| `FnSpec` `defaulted` (`Explicit`), `constexpr` (`Constexpr`) | once, at `= default` after the declarator (WP-067a; part of `FnSpec::LATE`, ORed in from `No`/`None` only) | sema |
| `ParamData::DEFAULT_ARG_PENDING`, `ParamData.default_arg` | the flag set at the declaration; the argument once, when the late-parsed tokens are parsed ([class.mem]/7) | parser / sema |
| `DeclNode.ty` | re-pointed for deduced return types and resolved exception specs | sema |
| `RedeclGroup.latest/definition` | on each redeclaration / definition | sema |
| `DeclFlags::{USED, REFERENCED, INVALID}` | monotone set | sema |
| lookup tables, specialization maps, `layouts`, `virtuals`, `vtables`, `consts`, `types` | insert-only | sema / Oven / `kiln_abi` |
| cold `member_overload` `template_args` (§5.10) | once, when the parser reaches the template-id after the overloaded access | sema |
| `templates.oper_lookups` (§8.5) | insert-only; one set per dependent operator expression, at its creation | sema / module-image importer |
| `templates.pattern_mem_inits` (§8.6) | once per constructor definition in a template, at the end of its ctor-initializer (before the body when it has none) | sema / module-image importer |
| `WrittenRefs` entries (§18) | append-only; `entity`/`found` of an overloaded name patched once by overload resolution; `enclosing` narrowed by declaration claims | parser / sema |

**Instantiation adds nodes, never rewrites patterns**: substituting a
pattern creates fresh decls/exprs/stmts (with `instantiated_from` links,
§8.3) appended to the arenas. Consequently instantiated bodies are retained
for the TU's life (§13 Q6).

**Every type an AST holds has a path** (WP-2120). The tables behind the
public fields are `#[doc(hidden)] pub`, their fields private, so that a
tooling client can name each type (a snapshot or a size account over an
`Ast`): `ast::InstantiationMeter`, `consts::{Node, AggRec, Pools}`,
`strings::Entry`, `types::args::{ArgTable, ListEntry}`,
`types::intern::{KeyedEntry, KeyedTable}`, `types::node::Store`,
`types::profile::{ProfileEntry, ProfileTable}`. They are not a stable
interface: they change with the representation.

## 3. Names
`DeclName(u32)`: a 3-bit tag in bits 29..=31 and a 29-bit payload.

| tag | name | payload |
|---|---|---|
| 0 | identifier | `Symbol` index (payload 0 + tag 0 = the empty name) |
| 1 | `operator@` | `OverloadedOperator` (`+`, `new[]`, `()`, `co_await`, `<=>`, ...) |
| 2 | constructor | index into `names.special` → canonical class `TypeId` |
| 3 | destructor | same |
| 4 | conversion function | index → canonical target `QualType` |
| 5 | literal operator | `Symbol` of the suffix |
| 6 | deduction guide | index → template `DeclId` |
| 7 | reserved | |

`names.special` is interned, so `DeclName` equality is `u32` equality and
`(context, DeclName)` is a hashable 8-byte lookup key.

## 4. Declarations
### 4.1 Header
```rust
struct DeclNode {        // 28 bytes
    kind: DeclKind,      // u8 (§4.2)
    flags: DeclFlags,    // u8: INVALID IMPLICIT USED REFERENCED HAS_ATTRS
                         //     HAS_LEXICAL_CTX DEPENDENT_CTX INJECTED
    misc: DeclMisc,      // u16: access(2) friend(2) local_extern(1) reserved(3, zero)
                         //      name_independent(1, P2169 `_`) linkage cache(3) visibility(2)
                         //      first(1) definition(1)
    name: DeclName,      // u32
    ctx: Option<DeclId>, // semantic DeclContext; None only for the TU
    next: Option<DeclId>,// next sibling in the *lexical* context's member list
    loc: Loc,            // the name's location ([dcl.decl]: the declarator-id)
    ty: Option<QualType>,// value decls: declared type; type decls: the declared type; else None
    data: u32,           // index into the kind's payload arena (0 = none)
}
```
- `DeclFlags::USED` records the completed translation unit's odr-use
  on the entity's first declaration (spec/sema.md §5.2, "The
  `DeclFlags::USED` contract").
- `misc.first`/`misc.definition` are query caches the arena owns
  (WP-655): set, `Ast::first(d) == d` / `Ast::definition(d) == Some(d)`;
  clear means "ask the redeclaration group" (§4.4). `DeclArena::push`
  computes them (a head's bits are ignored): a fresh group's first
  declaration, or a non-redeclarable non-template declaration, is first;
  a non-redeclarable declaration is its own definition. A template decl
  is first when its pattern is first and describes it; a concept always
  is; `Ast::set_definition(d)` sets `d`'s definition bit.
- The three reserved bits are zero: no declaration header records module
  ownership; the owner is `Ast::modules.owner(d)` (spec/modules.md), and
  the never-called `DeclMisc::with_module_ownership` and its enum were
  removed (WP-2477).
- The lexical context is stored in a sparse map `lexical_ctx: FxHashMap<
  DeclId, DeclId>` only when it differs from `ctx` (out-of-line member
  definitions, friends, local externs, redeclarations/definitions in a
  reopened namespace or linkage specification whose semantic `ctx` is an
  earlier opening): flag `HAS_LEXICAL_CTX`. For every written declaration
  `d` — including a definition or redeclaration of a class template
  explicit or partial specialization, variable template explicit or
  partial specialization, function template explicit specialization,
  member class specialization, or opaque enumeration that redeclares an
  earlier declaration — `DeclArena::lexical_ctx(d)` is the opening
  (namespace opening, linkage specification, class, or TU) that directly
  contains `d` (WP-3874).
- The namespace definition a namespace-scope declaration belongs to
  (clang's `getDeclContext()`, each `namespace N { }` a context of its
  own) is `ctx` unless the sparse map `written_ns` (memory row
  `written_ns`; snapshots carry it) says otherwise: for a qualified
  declarator naming a namespace (`int n::f() {}`), whose `ctx` is the
  first definition of `n`, the latest one when it is declared (what the
  qualifier's lookup found); for an explicit specialization of a
  function template, whose `ctx` is its template's, the definition it is
  written in or its qualifier names (WP-2725, WP-2626).
  `DeclArena::written_ns(d)` reads it, `set_written_ns` records it.
  Codegen's visibility walk starts there (spec/codegen.md §8).
- The declared type as written (sugar and placeholder included) of a
  deduced-placeholder variable or deduced-return function is stored in
  `ColdDeclData::written_decl_type: ColdMap<DeclId, QualType>` (memory
  row `written_decl_type`; snapshots and module images carry it;
  `DeclArena::written_decl_type(d)`, `AstBuilder::set_written_decl_type`;
  spec/types.md §8.4, WP-3640) only when the deduced part contains at
  least one written expression.
- Source range: the begin location (decl-specifiers start) is in the
  payload of kinds that need it for diagnostics; the end is computed.
- Identifier namespace (IDNS: ordinary / tag / member / namespace / label
  / template-param) is a function of `kind` and `misc.friend`/
  `local_extern`, not stored.

#### Silent failures (WP-3281)

`DeclArena::subst_failed(d) -> Option<SubstFailedKind>` (cold map
`subst_failed`, memory row `subst_failed`; the header has no spare flag
bit) marks a declaration kiln made `INVALID` while it was inside a
*trap* (a SFINAE context, or a diagnostic capture whose stash was then
discarded) that printed no error; the kind says what failed to form.
Sema writes it through its trap ledger only (spec/sema-templates.md
§5.7.3), at the end of the translation unit and before a snapshot;
`set_subst_failed` requires `INVALID` and keeps the first kind;
`subst_failed_decls()` lists the marks by id.

| value | `SubstFailedKind` | set on | its state |
|---|---|---|---|
| 1 | `FunctionSignature` | a function template specialization, or a deduction guide's, whose declaration failed to substitute ([temp.deduct.general]/8), or substituted while the frame trapped an error | substitution failed: type `ERROR`, no parameters; trapped error: full type and parameters. Neither is a usable specialization |
| 2 | `ExplicitSpecifier` | the same, when only its `explicit(expr)` failed ([temp.deduct.general]/7) | full type and parameters |
| 3 | `VariablePartialAmbiguity` | a variable template specialization whose partial-specialization choice was ambiguous ([temp.spec.partial.match]/1) | type `ERROR`, not listed as instantiated |
| 4 | `ClassPartialAmbiguity` | a class template specialization whose choice was ambiguous | a never-instantiated specialization (kind `Undeclared`, no definition, members or bases), still a nameable type (`X<int>*`) |
| 5 | `LocalOfFailedSignature` | an invalid declaration created while a kind 1 or 2 specialization failed to form (a parameter, a statement-expression's local), or whose owner chain reaches one | whatever its own failure left |
| 6 | `OtherTrapped` | any other invalidation under a trap or a discarded pack-expansion probe, and the duplicate of a definition merged from another unit's global module fragment (spec/modules.md §6) | as the site left it |

Value 0 is never written; `SubstFailedKind::from_value` gives `None`
for 0 and for any value above 6. A tooling client treats a kind it does
not know as indeterminate. The values are fixed: a new kind takes 7.

Not marked: a variable template specialization whose template or
matching partial specialization is only declared (a valid entity,
[temp.inst]/7); a class template specialization used inside its own
definition under a trap ([temp.inst]/2: the use's signature fails, the
class instantiates on its next use, valid); a candidate dropped for
unsatisfied constraints ([temp.deduct.general]/5: at clang compat 22 no
specialization is formed, at 19 it is formed and valid).

**The invariant.** In a translation unit without diagnosed errors,
every `INVALID` declaration reachable from the lists carries
`SUBST_FAILED` (`DeclArena::subst_failed`). An `INVALID` declaration
without it means kiln printed an error.

"Without diagnosed errors" means no diagnostic of error severity was
emitted. "Reachable from the lists" is the closure, from the translation
unit, over these lists and links:
- the member list of a record, an enumeration, a namespace (the
  translation unit is one) or a scope payload (`DeclArena::members`);
- a function's parameter list (`FunctionData::params`);
- the template parameter list of a template (`TemplateInfo::params`), a
  partial specialization (`PartialSpecInfo::params`) or a template
  template parameter (`TemplateParmInfo::params`);
- a template's pattern (`TemplateInfo::pattern`) and its specializations
  (`TemplateTables::specs_of`);
- the closure types whose `closure_owner` is a reached declaration.

The checker tests the stronger form: every `INVALID` declaration in the
arena, reachable or not.

**Rule A.** A declaration created while a marked kind 1 or 2
specialization S was formed belongs to something; none sits unmarked and
ownerless. From the declaration, ownership is followed until one of
these holds:
- it is kind 5 itself;
- it reaches S, or an independent entity formed as a side effect: a
  specialization (whose members belong to it), or an implicit deduction
  guide (memoised with its class template);
- a template is followed to its pattern;
- a template parameter is followed to the declaration whose parameter
  list holds it (a template, a partial specialization, a template
  template parameter); one older than the formation lists it;
- anything else is followed through `closure_owner`, else its lexical
  context; once that owner is older than the formation, the owner lists
  the declaration reached: as a member (a pattern through its template:
  `Al<int>` completed inside the failed signature lists its member
  template, whose pattern constructor and parameter are reached through
  it), or as a function's parameter.

Two exceptions are a known gap: valid scratch declarations held by no
list, built only to check or compare in every instantiation (not because
of the failure). Neither is `INVALID`, so the invariant is not affected.
- Constraint-satisfaction `ParmVar` copies. Satisfying a function
  template's trailing requires-clause substitutes its parameters into
  new `ParmVar`s whose context is the pattern; clang maps the
  specialization's own parameters instead
  (`addInstantiatedParametersToScope`). The checker accepts a `ParmVar`
  named like a parameter of its older function. One path from the lists
  reaches a copy: a variable template specialization first formed while
  the clause is satisfied stores its converted arguments as written
  (crates/kiln_sema/src/templ/var.rs:93 into `SpecInfo::args`,
  crates/kiln_ast/src/templates.rs:165), and a `decltype` argument keeps
  its operand (crates/kiln_ast/src/types/context.rs:185), a
  `DeclRefExpr` that names the copy: `v<decltype(x), int>` in
  `requires v<decltype(x), int>`. No other path exists. The substituted
  constraint expression is evaluated and dropped
  (crates/kiln_sema/src/templ/concepts/sat.rs:648); the satisfaction
  records and the atom cache keep a result, locations and text, no
  declaration (crates/kiln_sema/src/templ/concepts/mod.rs:38); a written
  reference or found set records only dependent lookups, and a
  parameter's name is resolved at the definition
  (crates/kiln_sema/src/written_specs.rs:93).
- Friend class template head comparison. Instantiating a qualified or
  enclosing-member friend class template (`template <class U> friend
  struct N::F;` or `template <class U> friend struct In;`) substitutes
  the friend's head only to compare it with `F`'s (`check_friend_class_head`,
  whereas an unqualified namespace-scope friend class template builds a
  substituted `ClassTemplateDecl` redeclaration that owns its head,
  WP-3781); Sema records that scratch head, and the checker accepts its
  parameters. No path
  from the lists reaches one. The compared head is passed only to
  `check_template_heads_match`
  (crates/kiln_sema/src/templ/equiv.rs:159), which compares, diagnoses
  and keeps nothing. Every type or expression naming one of its
  parameters depends on it, so it forms no specialization, satisfaction
  record or atom-cache entry; a written reference or found set records
  no template parameter, which is always found at the definition.

No written reference (`Ast::written_refs`) is keyed by a kind 1 or 2
specialization.

The checker `-fkiln-verify-subst-failed` (or `KILN_VERIFY_SUBST_FAILED=1`
in the environment; spec/harness.md) reports each violation of the
invariant and of rule A as an error. Snapshots carry the map (an unknown
kind is a `BadTag` decode error, spec/pch.md); module images do not: an
importer re-forms the specializations, and the marks with them
(spec/modules.md). The dump prints ` subst-failed=<kind>` after
` invalid` (spec/ast-dump.md).

### 4.2 Kinds and payloads
Context kinds (★) own a member list `members: Members { first, last }` (append O(1)
through `next`) and a lookup table (§4.3). Functions are the semantic
context of their parameters and local declarations but own neither (§4.3). `R` = redeclarable (payload starts with `Redecl { prev:
Option<DeclId>, group: RedeclGroupId }`). `T` = may be templated (§8.2).

| group | kinds |
|---|---|
| scopes | `TranslationUnit`★, `Namespace`★R (inline bit; inline children in an append-only side map), `NamespaceAlias`R, `LinkageSpec`★ (C / C++), `Export`★ (M4), `Empty`, `FileScopeAsm` |
| using | `UsingDirective`, `Using`, `UsingEnum`, `UsingShadow`, `ConstructorUsingShadow`, `UsingPack`, `UnresolvedUsingValue`, `UnresolvedUsingTypename`, `UnresolvedUsingIfExists` (M3) |
| types | `Typedef`R, `TypeAlias`R T, `Enum`★R T (scoped, fixed underlying type, `int_type`, promotion type), `EnumConstant` (value: `ConstValueId`), `CXXRecord`★R T (struct/class/union; lambda closure bit), `ClassTemplateSpecialization`★R, `ClassTemplatePartialSpecialization`★R |
| members | `Field` (bit-width `ExprId`, default member init, mutable, `[[no_unique_address]]`), `IndirectField` (chain into anonymous unions), `AccessSpec` (no payload: the access is `misc.access`), `Friend` (no payload: a friend type is `DeclNode.ty` and `data` the raw `DeclId` of the class its elaborated-type-specifier first declared, or 0; a befriended function or class has `ty` None and `data` its `DeclId` — `Decls::friend_target` → `FriendTarget::{Decl, Type { ty, owned_tag }}`; P2893 pack), `FriendTemplate` |
| functions | `Function`R T, `CXXMethod`R T, `CXXConstructor`R T, `CXXDestructor`R T, `CXXConversion`R T, `CXXDeductionGuide` T |
| variables | `Var`R T, `ParmVar`, `ImplicitParam` (`this`, coroutine frame), `Binding` (one structured-binding name; no payload: its expression and holding variable are cold, see below; P1061 pack M4+). The decomposed object of a structured binding declaration (clang's `DecompositionDecl`) is a `Var` with an empty name and the cold `decomp_bindings` list, not a kind of its own (WP-122), `VarTemplateSpecialization`R, `VarTemplatePartialSpecialization`R |
| templates | `ClassTemplate`R, `FunctionTemplate`R, `VarTemplate`R, `TypeAliasTemplate`R, `Concept`, `BuiltinTemplate` (`__make_integer_seq`, `__type_pack_element`), `TemplateTypeParm`, `NonTypeTemplateParm`, `TemplateTemplateParm`, `ImplicitConceptSpecialization`, `RequiresExprBody`★ |
| synthesized | `LifetimeExtendedTemporary` (payload `LetData { extending: DeclId, mangling_index: u32, value: Option<ConstValueId> }`; context the extending declaration's, in no member list or lookup table), `TemplateParamObject` (class-type NTTP object: type + `ConstValueId`), `StaticAssert` (cond `ExprId`, message `ExprId`, P2741), `ConstevalBlock` (the StaticAssert payload: cond = the call of the block's synthesized consteval lambda, no message; P3289R1, spec/consteval-blocks.md), `Label`, `ContractResultName` (P2900 `post(r: ...)`) |

**Reserved declaration kinds** (WP-2026). `UsingPack`, `FriendTemplate`,
`ImplicitParam` and `ImplicitConceptSpecialization` are in `DeclKind` but
nothing constructs them: a using-declarator pack (`using Ts::f...;`)
expands at instantiation into one `Using` per element (clang groups
them in a `UsingPackDecl`); a friend template is a `Friend` naming the
template; `this` is
`CXXThisExpr` and the coroutine frame has no declaration; a concept-id is
checked in place (spec/sema-templates.md). They are kept, not removed,
because the numbering is stable: `DeclKind as u8` is part of the ODR
definition hash (spec/abi.md, `ODR_DEF_SCHEME`), of the PCH snapshot and
of the module image, and removing one renumbers every later kind. A
consumer may treat them as unreachable; the match arms that name them
stay so a later kiln can start building one without a format change.


Using-family payloads (WP-062; one inline `Payload::None(u32)` word,
read with `Ast::using_target`/`Ast::using_qualifier`):

| kind | payload word | in lookup? | in member list? | builder |
|---|---|---|---|---|
| `UsingDirective` | nominated namespace (first declaration) | no | yes | pushed by Sema (`act_on_using_directive`) |
| `Using` | `NnsId` of the qualifier as written (0: none) | no | yes | `using_decl` |
| `UsingShadow` (implicit) | target declaration (or an `UnresolvedUsingIfExists`) | yes | yes | `using_shadow(h, target, prev)` |
| `UsingEnum` | the enumeration's definition | no | yes | `using_enum` |
| `NamespaceAlias` | aliased namespace or alias, as written | yes | yes | `namespace_alias(h, target, prev)` |
| `UnresolvedUsingIfExists` | 0 | no | no | `unresolved_using_if_exists` |

- `Ast::strip_shadow(d)` looks through a `UsingShadow`;
  `Ast::resolve_alias(d)` follows alias chains to the namespace's first
  declaration.
- `Ast::alias_chain(d)` (WP-3937) iterates the targets of a
  `NamespaceAlias` in hop order — each intermediate `NamespaceAlias`
  followed by the final `Namespace` as its first declaration (matching
  `Ast::resolve_alias(d)`). For a dependent namespace alias
  (`namespace X = [:r:];` in a template), whose target is stored as a
  `TypeAlias` carrying the splice (`kiln_sema/src/splice.rs`),
  `alias_chain` yields that `TypeAlias` as its last element rather than
  a `Namespace`. For
  `namespace A {} namespace B = A; namespace C = B; namespace D = C;`,
  `alias_chain(D)` yields `[C, B, A]`. Empty when `d` is not a
  `NamespaceAlias`; bounded to `10_000` hops (`Ast::MAX_ALIAS_HOPS`) so
  malformed cyclic chains terminate. Reuses `Ast::using_target` with no
  extra AST storage. `Ast::resolve_alias(d)` builds on it. Tests:
  `crates/kiln_ast/tests/builder.rs`, `crates/kiln_parse/tests/using_linkage.rs`.
- `prev` replaces an earlier shadow of the same target (or an earlier
  alias to the same namespace) in the lookup table; it is not yet a
  redeclaration-chain link (no `Redecl` payload for these kinds), so
  the dump prints no `prev`.
- `DeclRefExtra::found_decl` records the `UsingShadow` a `DeclRefExpr`'s
  name was found through (clang's `FoundDecl`).
- **Shadows of a using-declaration** (WP-2025, for tooling clients that
  read the `Ast` after the translation unit). `Ast::using_shadows(u)`
  gives the shadows using-declaration `u` introduced, in introduction
  order; `Ast::shadow_using(s)` the using-declaration of shadow `s`.
  Two write-once cold maps hold them: `using_shadows: ColdMap<DeclId,
  ListId>` (a `Using` or `UsingEnum` → a `ListId` of its shadows, no
  entry when it introduced none) and `shadow_using: ColdMap<DeclId,
  DeclId>` (the reverse). Sema writes both with
  `AstBuilder::set_using_shadows` once the declaration's last shadow is
  made: a namespace-, block- or class-scope `using N::f;` (one
  `UsingShadow` per declaration the lookup found, a repeated one too,
  WP-3403; none for an enumerator already a member of the class, an `UnresolvedUsingIfExists`'s for `using_if_exists`), an
  inheriting-constructor `using B::B;` (one `ConstructorUsingShadow` per
  constructor of the base, its implicit copy and move constructors
  included, one a constructor of the class hides marked hidden), and `using
  enum E;` (one per enumerator). A dependent using-declarator
  (`UnresolvedUsingValue`, `UnresolvedUsingTypename`) introduces none;
  the `Using` its instantiation makes in the class specialization (or in
  the instantiated function body) has the instantiation's shadows. A
  shadow a member of the class hides ([namespace.udecl]/4, /14) stays in
  the list, marked: `DeclArena::hidden_shadow(s)` names the member that
  hides it. The mark is the same whatever the order of the member and
  the using-declarator (WP-3145: `void f(); using B::f;` makes the shadow
  and marks it, as `using B::f; void f();` does), and it is decided by
  the class's `}` at the latest: an implicit member that hides a shadow
  (the copy or move assignment operator for `using B::operator=;`, the
  constructors for `using B::B;`) is declared there, so the record does
  not depend on what the rest of the unit uses (WP-3146). The dump
  leaves hidden shadows out, as clang's (which has none). The module image carries the link (each shadow record names
  its using-declaration's record, spec/modules.md §11.11 kind 21), and a
  snapshot carries the maps. Cost: a forward-map entry and an 8 B list
  span per using-declaration, 4 B per shadow in the list arena and a
  reverse-map entry per shadow (9 B live each); about 24 KB on a TU of
  fifteen standard headers, spec/landed/ast/WP-2025.md.
- **What a using-declaration names, for tooling clients** (WP-3403,
  [namespace.udecl]/1, /4, /14). The record alone answers which members
  a class-scope `using B::f;` names and which of them are hidden; a
  client needs no lookup of its own. The accessors are total:
  - `Ast::using_named(u)`: per shadow of `u`, in `using_shadows` order,
    a `UsingNamed { shadow, target, hider }`. The *named set* of `u` is
    the targets; the members `u` brings into its class are those whose
    `hider` is `None`. Empty for any other declaration, for a dependent
    using-declarator (read the `Using` of each specialization, whose
    marks are its own), and for a class-scope `using E::A;` naming an
    enumerator of a member enumeration: the enumerator is already a
    member of the class, so no shadow is made.
  - `Ast::shadow_hider(s)` (= `DeclArena::hidden_shadow`): the member
    of `s`'s class that hides it, `None` for a visible shadow or any
    other declaration.
  - `Ast::shadows_hidden_by(m)`: the shadows whose hider is `m`'s first
    declaration, in member order (a scan of the class's members, no
    storage): what renaming or removing `m` would make visible. Empty
    for anything but a member function or member function template.
  - `Ast::overridden_methods(m)`: the virtual functions `m` overrides,
    read at its first declaration, so any redeclaration answers.
  - `Ast::shadow_named(s)` (WP-3401, [namespace.udecl]/1): the shadow
    that `s`'s using-declarator named, when what its lookup found for
    `s`'s target was itself a using-shadow. In `namespace acme { using
    std::string; } using acme::string;` the second shadow's target is
    `std::string` (kiln, like clang, makes a shadow's target the entity,
    never a shadow), and `shadow_named` gives `acme`'s shadow. `None`
    for a shadow whose lookup found its target directly (declared in the
    scope searched, or made visible there by a using-directive: the
    directive route is not recorded), for the shadows of `using enum`
    (its enumerators are not looked up) and of an
    `UnresolvedUsingIfExists`, and for any other declaration.
    *Walking the chain:* the record is the first link only. A client
    reads `shadow_named(s)`, then `shadow_named` of that shadow, and so
    on; the chain ends at a shadow whose lookup found its target
    directly. Every link is a shadow of the same entity (its
    `strip_shadow` is `s`'s target), and a link is never `s` itself.
    The record is what the lookup found, not a redeclaration link: a
    using-declarator repeated through another base (*A repeated
    using-declarator* below) has its own record beside its `prev`, and
    `using B1::f;` names `B1`'s shadow only when `B1` has one. Per form:
    - namespace, block and class scope: one record per shadow of an
      overload set, each naming the shadow its own element was found
      through (`using Base::f;` where `Base` has `using Mid::f;` and a
      `void f(char);` of its own: `Base`'s shadows for `Mid::f`'s
      overloads, none for `Base::f(char)`); a hidden shadow keeps its
      record ([namespace.udecl]/14, either order);
    - an inheriting constructor (`using B::B;` where `B` has `using
      A::A;`): a `ConstructorUsingShadow` of an `A` constructor names
      `B`'s `ConstructorUsingShadow` of it, the nominated base's shadow
      it was inherited through (the same entry as
      `DeclArena::ctor_shadow_nominated`, clang's
      `getNominatedBaseClassShadowDecl`; no second row); one of a
      constructor `B` declares names none;
    - templates: a dependent using-declarator makes no shadows; each
      specialization's using-declaration (class or block scope) records
      what its own lookup found (`G<Base>`'s `using T::f;` names
      `Base`'s shadows, `G<Mid>`'s none); a non-dependent one is redone
      in each specialization with the pattern's records.

    Storage: `ColdDeclData::shadow_named: ColdMap<DeclId, DeclId>`
    (`UsingShadow` → the shadow found), written once by sema as the
    shadow is made (`introduce_shadow`, from `lookup::Found::shadow`); a
    shadow that found its target directly has no row, so the cost is a
    map entry per chained shadow only. A PCH snapshot carries the map; a
    module image carries it per shadow record (the `named` word,
    spec/modules.md §11.11 kind 21). The dump is unchanged, and no list
    changes order or targets.

  The rules the record keeps:
  - *One mark in either order.* A member declared before or after the
    using-declarator hides the shadow when the two correspond
    (`member_hides_using_target`, spec/sema.md "Member hiding"); the
    shadow is made either way. In a class template specialization the
    members are redone in declaration order, each through the parser's
    declarator actions (`act_on_declarator`), so a member function
    (template) redone after the using-declaration marks the shadows it
    hides as in a non-template class (`check_using_shadow_conflict`): a
    specialization's record has the same shape.
  - *Dependent correspondence.* In a pattern, a member whose
    parameter-type-list depends on a template parameter corresponds to
    no base member (`template <class T> struct D : B { using B::f; void
    f(T); };`: the pattern's shadow of `B::f(int)` is unmarked); each
    specialization marks per its arguments (`D<int>`'s is hidden by
    `D<int>::f(int)`, `D<char>`'s is not), in either order.
  - *The hider.* The member's declaration in the member-specification,
    which is its first declaration (`first(h) == h`), never an
    out-of-line definition. For a member template it is the
    `FunctionTemplate`; in a specialization, the specialization's
    member; for an implicitly-declared member, its implicit declaration
    (`DeclFlags::IMPLICIT`). It is exactly the member that corresponds
    to the shadow's target: the other overloads of that name hide
    nothing.
  - *Implicit hiders, by the class's `}`.* A mark never depends on what
    the unit uses. Every implicit member that can hide a shadow is
    declared by the class's `}` at the latest, and the mark is set when
    it is declared: the copy and move assignment operators for `using
    B::operator=;` (WP-3146), the default, copy and move constructors for
    `using B::B;` (declared eagerly, `HAS_INHERITED_CTOR`), in a class
    template specialization too. The `operator==` a defaulted
    `operator<=>` declares ([class.compare.default]/5) hides nothing:
    it is declared only when the class declares no `operator==`, and a
    `using B::operator==;` counts (clang 19, clang 22 and GCC 14 agree).
  - *A virtual override* hides the shadow of the function it overrides
    ([namespace.udecl]/14: members "override and/or hide"): one mark,
    whose hider is the overrider, in either order;
    `overridden_methods(hider)` tells an override from a plain hide.
  - *A conversion function* hides only the base's conversion function
    to the same type (the type is part of its name); a conversion
    function template cannot be named by a using-declarator.
  - *A repeated using-declarator.* A second class-scope
    using-declarator naming an entity another using-declarator of the
    class already introduced (through another class: `using B1::f;
    using B2::f;` with a virtual base `A` declaring `f`) makes its own
    shadow, which replaces the earlier one in lookup (as at namespace
    scope, and as clang chains `PrevShadow`). Each using-declaration
    keeps its shadow in its list, so both name the entity. There is no
    redeclaration group of shadows: two shadows of one class name one
    entity when their targets are the same declaration. A member that
    hides one of them marks every shadow of that entity in the class
    (`mark_hidden_shadow`).
  - *Lookup never finds a hidden shadow; the table holds it.*
    `Ast::lookup_local` is the raw per-context table ("no hiding") and
    returns a hidden shadow in either order, as both orders enter the
    shadow. Sema's lookup results never contain one (`lookup::Found`;
    the found declaration of a reference; the written-reference table's
    found sets, §18; an `UnresolvedLookupExpr`'s found list, §8.8,
    whether built from a lookup or substituted from its pattern: a
    substituted overload set leaves out an element whose shadow the
    specialization hides).

  Tests: `crates/kiln_parse/tests/using_hidden_shadow.rs` (each rule
  above, the snapshot round trip and totality),
  `crates/kiln_parse/tests/using_shadow_named.rs` (`shadow_named`: every
  form above, both orders, the snapshot and module image round trips),
  `crates/kiln_driver/tests/modules_image_using.rs` (the repeated
  using-declarators' marks in the module image; a class template's
  using-declarations are not in the image, spec/modules.md §11.11),
  `tests/conformance/namespace.udecl/p14-hidden-after-using-specialization-run.cpp`,
  `p14-repeated-using-through-bases-run.cpp`.
- **Repeated using-declarations and namespace aliases** ([namespace.udecl],
  [namespace.alias]; WP-2025 Q14). Two using-declarations of the same
  name in one scope are two `Using` declarations, never chained: each
  has its own shadows, and a shadow of a target an earlier shadow of the
  same scope already introduced (`using N::f; using N::f;` at namespace
  or block scope) is a new `UsingShadow` that replaces the earlier one in
  the lookup table (`prev` above), not a redeclaration of it
  (`Ast::first(s2) == s2`). In a class the second introduces nothing
  new through another class ([namespace.udecl]/10 diagnoses the same
  class twice). Two namespace aliases of one name (`namespace A = N;
  namespace A = N;`) are likewise two `NamespaceAlias` declarations, the
  later one in the lookup table, each its own first declaration; one
  naming another namespace is an error
  (`sema_redefinition_different_namespace_alias`). This matches the
  standard: a using-declarator and a namespace alias declare names, not
  entities ([basic.pre]/3 lists neither); both denote the same entity
  (`Ast::strip_shadow`, `Ast::resolve_alias`), which is what
  [namespace.udecl]/1 and [namespace.alias]/2 require. Pinned by
  `crates/kiln_parse/tests/using_linkage.rs` `repeated_using_and_alias`.

Hot payloads (dense arenas, one record per decl of the kind):
```rust
struct FunctionData {               // 24 bytes
    redecl: Redecl,                 // 8
    params: ListId,                 // ParmVar DeclIds
    body: Option<StmtId>,           // late-bound (§2.4)
    spec: FnSpec,                   // u32: storage(2) inline(1) implicit_inline(1) constexpr_kind(2: none/constexpr/consteval)
                                    //   virtual(1) pure(1) defaulted(2: no/=default/implicit) deleted(1) explicit(1)
                                    //   trivial(1) immediate_escalating(1) has_contracts(1) is_coroutine(1)
                                    //   escalated(1) variadic(1) override(1, bit 18) final(1, bit 19)
                                    //   explicit_object(1, bit 20) virtual_written(1, bit 21)
                                    //   storage_inherited(1, bit 22: storage taken from a previous
                                    //   declaration, not written; the dump omits it)
                                    //   not_selected(1, bit 23: a prospective destructor overload
                                    //   resolution did not select, [class.dtor]/4; LATE, set at `}`;
                                    //   `Ast::destructor` skips it; the dump omits it)
                                    //   return_deduced(1, bit 24: the return type was deduced from
                                    //   a placeholder, so the declared type is not the type as
                                    //   written; LATE; read by the linkage computation, WP-389)
                                    //   exc_spec_computed(1, bit 25: the exception specification was
                                    //   computed, not written; LATE, set on every redeclaration when
                                    //   sema resolves `ExcSpec::Deferred` (implicit or defaulted
                                    //   special member, defaulted comparison); WP-2505, below)
                                    //   (`virtual` is semantic: written or overriding; `virtual_written`
                                    //   is the specifier, which the dump prints. LATE bits, set after
                                    //   the body or at `}`: trivial, has_contracts, is_coroutine,
                                    //   escalated, deleted)
    templ: TemplLink,               // §8.2
}
```

A function's exception specification lives on its type
(`FunctionProto`'s `ExcSpec`). Once a deferred one is resolved
([except.spec]/7-8: an implicitly declared or explicitly defaulted
special member without a written specification, a defaulted comparison)
the type holds the result, the same type a written specification gives;
so `S() noexcept(false) = default;` and `S() = default;` computed to be
potentially-throwing have one type. `Ast::exception_spec_computed(f)`
tells them apart for tooling clients (WP-2505): true while the type
still defers to `f`'s entity (`ExcSpec::Deferred(first(f))`) or after
sema resolved it (`FnSpec::exc_spec_computed`), false for a written
specification on a defaulted function, and false for a specialization
whose written specification waits for instantiation (deferred to its
pattern). A member's written *noexcept-specifier* parsed late in the
complete-class context also defers to the member until it is parsed.
PCH snapshots carry it with `FnSpec` (no schema change, so no
`FORMAT_VERSION` bump: a snapshot of another kiln build is replayed
anyway, spec/pch.md "Format versioning"); module images carry it as
bit 25 of the function specifier bits (`IMAGE_VERSION` 83). Pinned by `crates/kiln_driver/tests/front_end.rs`
`exception_spec_computed_vs_written`.

```rust
struct VarData {                    // 24 bytes
    redecl: Redecl,
    init: Option<ExprId>,
    spec: VarSpec,                  // u32: storage(3) tls(2) init_style(2: c/call/list/paren-list) constexpr(1) constinit(1)
                                    //   inline(1) nrvo(1) exception_var(1) cxx_for_range(1) inline_implied(1)
                                    //   placeholder(2: none/auto/decltype(auto)/__auto_type, bits 14-15)
                                    //   static_init_fact(8, bits 16-23, §25.3; not in module images)
    eval: VarEval,                  // u32, §9.2: 0 NotEvaluated | MAX Evaluating | MAX-1 NotConstant | else ConstValueId
    templ: TemplLink,
}
struct RecordData { redecl: Redecl, members: Members /*first, last*/,
                    bases: ListId /*1-based indices into DeclArena::base_specs*/,
                    defn: DefinitionBits /*u64, clang's DefinitionData flags; bits 24–49
                                            spec/sema-class.md §2.9, bit 50 FINAL, 51 LAMBDA_CAPTURES,
                                            52 HAS_FLEXIBLE_ARRAY_MEMBER, 53 TRIVIAL_ABI, 54–56
                                            {COPY_CTOR,MOVE_CTOR,DTOR}_FOR_CALL (spec/abi.md §8.25)*/,
                    templ: TemplLink, lambda: Option<LambdaId>, tag: TagKind /*struct/class/union*/ }   // 40 bytes
struct BaseSpec { ty: QualType /*as written*/, loc: Loc, is_virtual: bool,
                  access: Access /*as written; None if defaulted*/, pack_expansion: bool, ... }
```
(For the exact written token/byte extents of base-specifiers, mem-initializers,
and their `:` / `,` punctuation, see §27.)
Cold data (only some decls have it) lives in `FxHashMap<DeclId, _>`
maps: class features (spec/sema-class.md §8.1) — `ctor_inits` (a `ListId`
of `CtorInit { target: u32, kind: CtorInitKind /*Base, VirtualBase, Field,
IndirectField, Delegating*/, written_index: u8 /*IMPLICIT = 255*/, init:
ExprId, loc }` in initialization order, read by `Ast::ctor_inits`),
`overrides` (`ListId` of overridden methods), `friends` (`ListId` of a
class's befriended first declarations), `key_function`, `dtor_delete` (the
operator delete a virtual destructor uses), `record_pack` —
`= delete("reason")` messages (P2573), `explicit(expr)`, trailing
requires-clauses, contract lists (P2900: `contracts`, a `ListId` of the
`ContractAssertStmt`s of a function's `pre`/`post` specifiers in written
order, keyed by the declaration that wrote them; `Ast::function_contracts`;
spec/contracts.md §4), `asm` labels,
default arguments of templates, alignment overrides, deprecation messages.
A cold map costs ~16 B per *entry* and nothing for decls without one;
fields used by fewer than ~5% of decls of a kind go there.

- `asm_label: ColdMap<DeclId, StringLitId>` (WP-063): the GNU asm label
  of a function or variable, keyed by the entity's *first* declaration
  (a label on any redeclaration names the entity); each declaration
  also carries an `AsmLabel` attribute (§7).
- `declarator_end: ColdMap<DeclId, Loc>` (WP-370, WP-381, WP-428): for a
  function (member, or at namespace or block scope) declared without a
  body, or defined by `= default`/`= delete`, the end of its declaration
  (clang `getEndLoc` before a body is attached): the start of the
  declarator's last token (`Declarator::end`), or for an `= default`/`=
  delete` written in a class the last character of the keyword (clang
  `ParseCXXInlineMethodDef` `setRangeEnd(KWEndLoc)`). An instantiation
  reads its pattern's, except one whose definition was instantiated from
  an out-of-line pattern definition, which copies that definition's
  (`AstBuilder::relocate_to_pattern_definition`). sema.md §7.13 points a
  note there; a defaulted assignment operator is defined there
  (sema-class.md §4.4).
- `builtin_id: ColdMap<DeclId, u32>` (WP-063): the builtin id of an
  implicit builtin `Function` decl, read through
  `DeclArena::builtin_id(d)`. Ids and spellings are in
  `kiln_ast::decl::builtin` (`IS_CONSTANT_EVALUATED = 722`, clang's
  numbering; `ALL`; `by_name`). Landed (WP-140): the C string builtins
  `STRCMP` (1140), `STRNCMP`, `STRCHR`, `STRRCHR`, `STRPBRK`, `STRSTR`,
  `WCSCMP`, `WCSNCMP`, `WCSCHR` (1386).
- Structured bindings (WP-122, sema.md §4.9). Write-once cold maps:
  `decomp_bindings: ColdMap<DeclId, ListId>` (decomposed `Var` → its
  `Binding`s, in order), `binding_decomp` (`Binding` → that `Var`),
  `binding_expr: ColdMap<DeclId, ExprId>` (the binding expression:
  `e[i]`, `e.m`, or a `DeclRefExpr` to the holding variable) and
  `binding_var` (`Binding` → holding variable, tuple-like only).
  `DeclArena::set_decomp_bindings(v, list, bindings)` and
  `set_binding(b, expr, holding)` write them; `decomp_bindings`,
  `is_decomposition`, `binding_decomp`, `binding_expr` and
  `binding_var` read them; `is_holding_var(h)` scans `binding_var` (the
  Oven's test of a temporary it extends, after cheaper ones). `AstBuilder::binding(head)` creates a
  `Binding` (type set later by sema), `set_decomposition(v, bindings)`
  links them, and `holding_var(head, ty, spec)` creates the implicit
  (`implicit`) `Var` a tuple-like binding refers to: a member of its
  lexical context that name lookup never finds. The dump prints the `Var` as `DecompositionDecl`
  (spec/ast-dump.md §3).
- `AstBuilder::linkage_spec_head(head, lang)` creates a
  `LinkageSpecDecl` from a full `DeclHead`, so implicit ones get
  `IMPLICIT` at creation (`linkage_spec` delegates to it).
- `AstBuilder::unlinked_alias(head, underlying)` (WP-119) creates a
  `TypeAlias` decl with its typedef type that is entered in no lookup
  table and no context's member list: Sema's dependent-scope marker for
  a dependent `decltype(e)::` qualifier (sema.md §4.3.1).
- **Written nested-name-specifier on declarations** (`Ast::decl_qualifier`,
  WP-3690). `Ast::decl_qualifier(d: DeclId) -> Option<NnsId>` returns the
  nested-name-specifier written on `d` with its template arguments, alias
  template specializations, typedef names and namespace aliases kept as
  written (sugared `TemplateSpecialization` with `ArgView::Expr` written
  arguments, `Typedef`, `NamespaceAlias`), never only the canonical or
  converted form; `None` when `d` was written unqualified.
  - *Storage and `using_qualifier` consistency:* `Using`,
    `UnresolvedUsingValue`, and `UnresolvedUsingTypename` keep their
    qualifier inline in their free `DeclNode.data` word
    (`Ast::using_qualifier`). Every other kind either has a dense
    fixed-size payload arena or already uses `DeclNode.data` (e.g.,
    `UsingEnum` stores the enum's definition, `Friend` stores its target
    or owned tag, templates store their `TemplateInfo` index), so their
    written qualifier lives in the write-once sparse map
    `ColdDeclData::decl_qualifier: ColdMap<DeclId, NnsId>` (0 bytes per
    unqualified declaration). `Ast::decl_qualifier(d)` checks
    `using_qualifier(d)` first, then `DeclArena::decl_qualifier(d)`, and
    for a template declaration (`ClassTemplate`, `FunctionTemplate`,
    `VarTemplate`, `TypeAliasTemplate`) forwards to its pattern's entry
    (each template redeclaration has its own pattern).
  - *Declaration kinds carrying `decl_qualifier`:* qualified functions,
    member functions, constructors, destructors, and conversion functions
    (`Function`, `CXXMethod`, `CXXConstructor`, `CXXDestructor`,
    `CXXConversion`, including explicit specializations and out-of-line
    member definitions); qualified variables and static data members
    (`Var`, `VarTemplateSpecialization`, `VarTemplatePartialSpecialization`);
    qualified nested classes, enumerations, and class template partial or
    explicit specializations (`CXXRecord`, `Enum`,
    `ClassTemplateSpecialization`, `ClassTemplatePartialSpecialization`);
    member templates (via their pattern); `Using`, `UnresolvedUsingValue`,
    `UnresolvedUsingTypename`, and `UsingEnum` (substituted when a
    template containing `using enum` is instantiated); and qualified
    `Friend` declarations (both friend types and friend
    functions/members/templates, and also on a newly created befriended
    function redeclaration). Two redeclarations of one entity (e.g.,
    `template <> int Q<1>::s;` and
    `template <> int Q<sizeof(one(0))>::s = 5;`) are distinct `DeclId`s
    and each keeps its own written `NnsId` (`same_nns` holds). Explicit
    instantiations are stored separately (below), so `Ast::decl_qualifier`
    reflects only the declaration's own declarator-id/tag/using/friend
    qualifier (an instantiated specialization or member whose declaration
    came from the template pattern returns `None`, and an explicit
    specialization keeps its own `decl_qualifier` even if later explicit
    instantiations target it).
  - *Explicit instantiations* (`Ast::explicit_inst_qualifiers`, WP-3721):
    kiln does not allocate a separate `DeclId` for an explicit
    instantiation; it updates `SpecInfo` / `MemberSpecInfo` on the
    canonical first declaration `first(d)` of the explicitly instantiated
    specialization or member (`ClassTemplateSpecialization` for
    `[extern] template struct m::X<int>;`, member `Var`/`CXXMethod`/
    `CXXConstructor`/`CXXDestructor`/`CXXConversion`/`CXXRecord` for
    `[extern] template int Q<2>::s;` etc., `Function` /
    `VarTemplateSpecialization` for `[extern] template void n::g<int>(int);`
    / `[extern] template int n::vt<int>;`) — the same `DeclId` keyed by
    `explicit_member_insts`, `late_explicit_insts`, and
    `DeclExtents::rows_of(d)`. Because one TU may contain multiple explicit
    instantiations targeting the same entity with different written
    qualifiers (e.g., `extern template int n::S<int>::f();` followed by
    `template int a::S<int>::f();`), every explicit instantiation is
    appended in source order to
    `TemplateTables::explicit_inst_qualifiers: FxHashMap<DeclId, Vec<(Loc, Option<NnsId>)>>`
    (0 bytes for entities with no explicit instantiation), queried via
    `Ast::explicit_inst_qualifiers(d) -> impl Iterator<Item = (Loc, Option<NnsId>)>`
    (keying on `self.first(d)`). Each entry records the location of the
    directive's `extern` keyword (for an explicit instantiation declaration)
    or `template` keyword (for an explicit instantiation definition) and
    `Some(nns)` when written qualified (sugar kept as written) or `None`
    when written unqualified. Explicit instantiations that have no effect
    (one after an explicit specialization, a redundant `extern template`
    declaration, or a diagnosed duplicate definition / declaration after
    definition / exception-specification mismatch) are still recorded in
    source order because they remain written tokens.
  - *Serialization and dumps:* PCH snapshots carry `ColdDeclData::decl_qualifier`
    (`FORMAT_VERSION` 192) and `TemplateTables::explicit_inst_qualifiers`
    (`FORMAT_VERSION` 193). Module declaration images (`IMAGE_VERSION` 106)
    carry `decl_qualifiers` for carried declarations, `ExplInst::qualifiers`
    for explicit class template instantiations, and
    `explicit_inst_qualifiers` for other carried declarations (such as
    explicit function template instantiation declarations and explicit
    specializations targeted by no-effect explicit instantiations).
    Keyed written refs (`-fkiln-written-ref-keys`) keep their canonical
    keys unchanged, and `-fdump-ast` stays aligned with the clang JSON
    oracle (`xtask clang-ast`), which prints qualifiers inline only on
    `UsingDecl`.
  - Tests: `crates/kiln_parse/tests/decl_qualifier.rs`
    (`written_qualifiers_for_declarators_using_enum_friends_and_insts`,
    `two_specializations_same_entity_keep_distinct_written_qualifiers`,
    `alias_template_typedef_and_written_expr_args_keep_sugar`,
    `multiple_explicit_instantiations_keep_every_written_qualifier_in_order`,
    `no_effect_and_duplicate_explicit_instantiations_keep_their_qualifiers`),
    `crates/kiln_driver/tests/decl_qualifier_carry.rs`
    (`decl_qualifiers_survive_a_snapshot`,
    `decl_qualifiers_survive_a_declaration_image`),
    `crates/kiln_sema/src/bmi_image/written.rs`
    (`decl_qualifiers_round_trip`, `explicit_inst_qualifiers_round_trip`).

### 4.3 DeclContext lookup tables
- **One global table** `FxHashMap<(DeclId /*semantic ctx*/, DeclName),
  LookupEntry>`. `LookupEntry(u32)`: top bit clear = a single `DeclId`
  (so decl ids are capped at 2^31 − 1; exhaustion is fatal); set = index into `sets: Vec<SmallVec<[DeclId; 4]>>` (overload sets,
  tag + non-tag pairs `struct stat` / `stat()`, P2169 multiple `_`).
- The entry holds the **latest** declaration of each entity
  (redeclarations replace their predecessor in place, keeping overload-set
  order = order of first declaration).
- **Transparent contexts** (`LinkageSpec`, `Export`, unscoped `Enum`
  enumerators, anonymous unions/structs' `IndirectField`s) insert each
  name into the nearest non-transparent enclosing context as well as (for
  enums and anonymous records) their own.
- **Entry flags** (`LookupFlags`, stored with each `DeclId` of an entry):
  `VIA_INLINE` (below) and `ADL_ONLY` — a function first declared by a
  friend declaration, visible only to argument-dependent and
  redeclaration lookup until redeclared at namespace scope
  ([namespace.memdef]/3; owned by spec/sema-overload.md §2.3).
- **Inline namespaces**: names declared in inline namespace `I` are also
  inserted into each enclosing namespace up the chain of inline
  namespaces, flagged `via_inline` in the set entry ([namespace.def]/7);
  `inline_children: FxHashMap<DeclId, Vec<DeclId>>` serves ADL's
  associated namespaces (namespaces reopen, so this cannot be a `ListId`).
- Function-local scopes are **not** tables: block-scope lookup is sema's
  scope stack during parsing; afterwards function bodies are reached only
  through ids. Class scopes, namespaces and the TU are tables.
- Lookup *rules* for unqualified lookup, class member lookup, ADL, and
  two-phase lookup are sema's; the AST answers `lookup_local(ctx, name) ->
  LookupResult`, `members(ctx) -> impl Iterator<DeclId>` (lexical order), and
  owns the unified namespace-qualified lookup core (§4.3.2) that both
  `Sema::lookup_qualified_walk` and tooling clients share. For every
  namespace opening (and linkage specification) `opening`,
  `members(opening)` lists exactly the declarations written directly in
  `opening`, in declaration order, each with `lexical_ctx(d) == Some(opening)`
  — including redeclarations and definitions of explicit and partial
  specializations and opaque enumerations declared in an earlier opening
  (WP-3874).
- **Using-directives** (WP-339): `using_dirs: FxHashMap<DeclId,
  Vec<DeclId>>` records, per namespace or TU (primary context), the
  namespaces its namespace-scope `using namespace` directives nominate
  (first declarations, deduplicated, in source order).
  `Ast::add_using_directive(ctx, n)` records one, also on each enclosing
  namespace of an inline `ctx` up to the first non-inline one
  ([namespace.def.general]/7); `LookupTables::using_directives(ctx)` and
  `has_no_using_directives()` read them. Adding one bumps the table
  generation. Block-scope directives are sema's scope stack.
  `LookupTables::keys()` iterates every `(context, name)` key, in no
  order (a scan of the whole table, for §4.3.1's written-name check).

#### 4.3.1 Qualified lookup into a namespace on the finished unit (WP-3848)
For tooling clients that read the `Ast` after the translation unit (no
live sema), `kiln_ast::ns_lookup` answers `N::name` by [namespace.qual]/2,
on the unit as it is or under a counterfactual view (a client moving
declarations asks what lookup would find after the move; kiln applies the
hiding, the closure and the using-declarations, the client does not):

```rust
pub enum NsRef { Real(DeclId), New(u32 /* index into cf.new_ns */) }
pub struct NewNs { pub parent: NsRef, pub name: Symbol, pub inline: bool }
pub struct NsCounterfactual<'a> {
    pub new_ns: &'a [NewNs],
    pub rehome_ns: &'a [(DeclId /*namespace*/, NsRef /*new parent*/)],
    pub add: &'a [(NsRef /*namespace*/, DeclId)],
    pub remove: &'a [(NsRef /*namespace*/, DeclId)],
}                                   // Default / NsCounterfactual::NONE: the unit
pub fn lookup_in_namespace(ast: &Ast, ns: NsRef, name: DeclName,
                           cf: &NsCounterfactual) -> Result<NsLookup, NsViewError>
pub fn resolve_ns_path(ast: &Ast, cf: &NsCounterfactual, from: NsRef,
                       path: &[Symbol]) -> Result<Option<NsRef>, NsViewError>
pub fn ns_closure(ast: &Ast, ns: NsRef, cf: &NsCounterfactual)
                  -> Result<Vec<(NsRef, Vec<NsRef> /*path*/)>, NsViewError>
pub struct NsLookup { pub found: Vec<NsFound> }
pub struct NsFound { pub decl: NsRef, pub how: NsHow }
pub enum NsHow { Own, Inline { via: NsRef }, UsingDecl(NsUsing),
                 Directive { path: Vec<NsRef>, directive: Option<DeclId>, held: NsHeld } }
pub enum NsHeld { Own, Inline { via: NsRef }, UsingDecl(NsUsing) }
pub struct NsUsing { pub using_decl: Option<DeclId>, pub shadow: Option<DeclId>,
                     pub at: NsRef, pub set: NsUsingSet }
pub enum NsUsingSet { Unit, Recomputed, NotRecomputed }
pub enum NsViewError { NoSuchDecl(DeclId), NoSuchNewNs(u32), NotANamespace(DeclId),
                       RehomeNotNamespace(DeclId), NamespaceInAddRemove(DeclId),
                       NotAMember { ns: NsRef, decl: DeclId }, ParentCycle(NsRef),
                       NotPlainText(DeclId), MacroStateDiffers(Symbol),
                       PositionBuiltin, MacroStateUnknown, Unanswerable(DeclId),
                       UsingNamesNothing(DeclId) }
impl Ast {
    pub fn macro_state_at(&self, name: Symbol, at: Loc) -> Option<MacroState>;
}
pub enum MacroState { Undefined, Defined(u32) }
```

- **Rule.** `ns` is a namespace (any declaration of it, or an alias,
  followed), the translation unit (`::name`), or a view namespace; `name`
  is any `DeclName` the tables key (identifiers, operator-function-ids).
  It answers *ordinary* qualified lookup ([namespace.qual]/2: `N::name`
  in an expression or a declarator), which considers every kind of
  declaration. It does not answer the type-only lookups, which ignore
  what is not a type (or namespace) and so may search the closure past
  an own set that holds only non-types: the name after a class-key or
  `enum` (`struct N::S`, [basic.lookup.elab]) and a nested-name-specifier
  component (`N::S::m`, [basic.lookup.qual.general]/1). With
  `namespace D { struct S {}; } namespace N { int S; using namespace D; }`,
  `N::S` is the variable alone, while `struct N::S` names `D::S`, which
  this query does not report. `resolve_ns_path` does the
  nested-name-specifier lookup for namespaces.
  The *own set* of a namespace `X` is what `X` declares under `name`
  (all reopenings) plus what its inline namespace set declares
  ([namespace.def.general]/7), without `ADL_ONLY` hidden friends
  ([namespace.memdef]/3). If `N`'s own set is not empty it is the result
  and the using-directive closure is not searched. Otherwise the result
  is the union of the own sets of the namespaces of `N`'s closure: the
  namespaces nominated by `N`'s namespace-scope using-directives (those of
  its inline namespaces included, §4.3), then transitively those
  nominated by each nominated namespace whose own set is empty. Each
  namespace is searched once, so a cycle ends; `N` itself is never
  searched again. Block-scope directives are not in the tables and are
  not followed; an unnamed namespace is reached through its implicit
  directive ([namespace.unnamed]/1). The answer is the one at the end of
  the unit: the point of the query does not matter (a position-aware
  variant is WP-3696 package 5a); a using-declaration's own point does
  (below).
- **Sets, never verdicts.** Every member of an overload set is returned;
  ambiguity (two namespaces of the closure) is not resolved. A class or
  enumeration and a variable, function or enumerator of its name in one
  own set are both reported: the client applies [basic.scope.hiding]/2
  (in an ordinary lookup the type is hidden). Each entity is reported once (by first
  declaration); one both declared in a namespace and named by that
  namespace's own using-declaration (`using ::f;` in `::`) is reported
  `Own`. `decl` is `Real(d)`, `d` the latest declaration of its
  entity (under a view, in declaration order: of declarations added
  together, the last) or what a using-declaration brings in, or `New(i)` for a view
  namespace found by its name (`NsFound::decl_id` gives the `DeclId` when
  there is one).
- **How** (`NsHow`). `Own`: declared in `N`. `Inline { via }`: declared
  in inline namespace `via` (the innermost; first declaration or view
  namespace) of `N`'s set. `UsingDecl(NsUsing)`: brought in by a
  using-declaration of `N` or its inline set (this wins over `Inline`):
  `using_decl` is the `Using`/`UsingEnum`, `shadow` the unit's
  `UsingShadow` of that declaration (`None` when only the view brings it
  in), `at` the namespace holding the using-declaration (where the unit
  declares it, or the `add` namespace), `set` below.
  `Directive { path, directive, held }`: found through the closure;
  `path` lists the nominated namespaces (first declarations) from the one
  `N`'s directive names to the one holding the declaration, `held` how
  that namespace holds it (the three variants above), and `directive` is
  the earliest `UsingDirective` declaration in `N` (any reopening, its
  inline set, through `extern "C++"`/`export` blocks; an `add`ed one after
  the unit's) that nominates `path[0]`. Every recorded directive has its
  declaration (parsed or imported from a module image), so `None` is not
  expected on a finished unit.
- **Order guarantees.** Own results: table order (order of first
  declaration, §4.3); under a view that changes the namespace tree, then
  the entries of real namespaces moved into the inline set, re-homed and
  new namespaces named `name`; then `add`s in slice order. A
  using-declaration contributes, at its first entry, its whole set in the
  order of the recomputing lookup. Directive results: the closure is
  walked breadth first, each namespace's directives in declaration order
  (`add`ed ones last, in slice order), so `path` is a shortest chain and,
  among chains of that length, the first in declaration order; results
  come in that visiting order, each namespace's own set in its order. An
  entity two chains reach is reported once, with the first chain so found
  (the shortest).
- **Exact or refused.** Under a view kiln answers exactly or says it
  cannot: a refused using-declaration set is flagged
  (`NsUsingSet::NotRecomputed`), a refused lookup is
  `NsViewError::Unanswerable`, a view that makes the program ill-formed
  is `NsViewError::UsingNamesNothing`. Preprocessing checks have the
  closed refusals below. Every unflagged answer is exact.
- **Contract.** Let P be the unit and V a view, and P′ any program
  obtained by pasting each added declaration's text anywhere in an
  member gap of an opening of its destination and deleting each removed
  one. A namespace created by the view opens at a member gap of its
  parent. Text inside an existing member belongs to that member's scope.
  "Well-formed" means kiln's own front end accepts the program with no
  error. If P′ is well-formed apart from the outcomes of the queried
  lookups themselves, and the view returns `Ok` with no `NotRecomputed`
  flag, the result equals kiln's plain query on P′, an ambiguous result
  (several entities) and an empty one (nothing found) included: the
  queried lookup's own failure is an answer, not "anything". Same
  declarations (kept ones by identity, moved ones by their pasted
  copies), same `how`, same entity grouping, for every placement. If P′
  is ill-formed elsewhere (conflicts in the destination and the like),
  any result is permitted: the conflict refusals below are best-effort
  diagnostics, not part of the contract. The tests check the contract
  differentially (`assert_view_matches_move`): each view written out as
  a program with the added declarations pasted at the start of their
  destination's first opening and, separately, at the end of its last
  opening, parsed by kiln and asked the plain query, a rejected program
  skipped. The added declarations are pasted in declaration order
  (moved redeclarations keep their order). Each found entity is
  compared by its namespace's path and the texts of its declarations
  there, the reported declaration by its text and its ordinal among
  them, a namespace by its path, and `how` by namespace paths and the
  text and namespace of the using-declaration or directive taken.
- **Pasted text.** The pasted text of an added declaration is its extent's
  file text. Comments and whitespace may vary if the preprocessing
  tokens and their whitespace separation are preserved. P′ uses these
  extents.
- **Declarative bindings (V-decl).** An answer reads the declarative
  references of a paste: signatures, using-declarators, using-directives,
  namespace aliases, specialization and friend targets, and elaborated
  type specifiers that can declare. It checks that each such reference
  used in the answer names the image of its original entity at every
  placement. The answer does not read the bindings of a function body,
  initializer or default argument.
- **Requalified pastes.** The same answer holds after inserting namespace
  qualifiers before the first tokens of written names if every insertion
  is admissible and exact certification of that paste assigns every
  requalified reference a written-reference projection verdict of
  `Same` against the unit. Admissibility and certification of such
  insertions are separate operations; namespace view lookup currently
  certifies the original extents and keeps its refusals.
- **Counterfactual view.** `NsCounterfactual::NONE` (or `default()`) is
  the plain answer, on the plain path (the unit's tables and shadows,
  `NsUsingSet::Unit`; no extra work or allocation). Otherwise:
  - `new_ns[i]` is a namespace that does not exist in the unit, named
    `NsRef::New(i)`, a member of `parent` under `name`, inline if
    `inline` (then its members are its parent's, as for a real one). It
    has no members but what the view adds.
  - `rehome_ns (d, p)`: namespace declaration `d` (not an alias) keeps its
    identity and its whole content (members, using-directives, inline
    namespaces, nested ones included) and becomes a member of `p`: its
    name leaves its old parent and is found in `p`; if it is inline, its
    members leave the old parent's inline set and join `p`'s. The last
    entry for a namespace wins. This is the only way to move a namespace.
  - Layout collisions are refused, every lookup under the view
    `Unanswerable` ([namespace.def.general]/2 looks the name up in the
    parent and its inline namespace set): a namespace re-homed or created
    where the new parent (or a namespace of its inline set in the view)
    declares its name (a namespace, which it would extend: the view does
    not merge namespaces; anything else, an error), where the view adds a
    declaration of the name, or where another re-homed or new namespace
    takes the same name. Re-homing an unnamed namespace (its implicit
    using-directive, [namespace.unnamed]/1, stays with the old parent)
    and creating one are refused too. The blame is the declaration met,
    else the namespace (for a new one, its nearest real enclosing
    namespace). Rule L1 also refuses creation of a namespace when its
    parent is inline and an ancestor reached through inline parents has
    a namespace of the same name in its lookup table. That ancestor's
    namespace opening could extend the new namespace. The refusal names
    the colliding declaration.
  - Re-homing a namespace (`rehome_ns (d, p)`) moves source text (WP-4178):
    every non-implicit opening of `d` is cut from its original parent and
    pasted into `p` (last entry for a namespace wins; a no-op re-home whose
    effective parent equals `d`'s original parent moves no text). Therefore
    PP1 (plain run of every opening), PP2 (macro state of every identifier
    in every opening at every placement gap of `p`), and PP3 (preprocessor
    and compiler position builtins — including moved `__PRETTY_FUNCTION__`,
    moved `__LINE__`/`__COUNTER__`/`__builtin_*`, and kept position sites
    shifted by cutting or pasting the openings) apply to every effective
    `rehome_ns` entry just as they apply to `remove` + `add` across all
    counterfactual views (`FriendView::binding` separately refuses layout
    edits with `-F:layout`).
  - A cut or paste needs a plain run of file text (L-pp, PP1).
    Both ends must be in one file instance. A complete outermost macro
    invocation can be part of the run. A directive (including an
    executed `_Pragma`), inclusion, or macro invocation crossing an extent
    boundary causes
    `NotPlainText(decl)` (`-layout:plain-text`). Hash characters inside
    comments or literals are ordinary text. PP1 uses the preprocessor's
    directive sites and the source manager's outermost macro invocations.
  - Every identifier subject to macro lookup in pasted text needs the same
    macro state as in the original extent at every placement (L-pp, PP2).
    This includes identifiers evaluated for expansion in the text, macro names
    and non-parameter replacement-list identifiers at every expansion depth,
    pre-expanded macro arguments (including when currently undefined, as in
    `XSTR(T)`), and identifiers produced by expansion, including `##` results.
    Identifiers consumed solely as unexpanded `#x` stringize operands or `##`
    paste operands (and macro parameter placeholders in replacement lists) are
    excluded because their macro state cannot change the resulting tokens. Two
    active definitions match by parameter and replacement-token identity
    ([cpp.replace]/2), including inter-token whitespace separation. A
    definition may be repeated or restored without changing the state checked.
    Macro events come from actual preprocessing in translation order,
    including entering and returning from headers, header-unit imports,
    `#undef` and `pop_macro`. A state entered only in a header while its
    includer is suspended does not apply to member gaps in that includer.
    A new namespace is spelled as `namespace name { … }` or
    `inline namespace name { … }`. Each generated identifier and
    keyword, including every name in nested generated openings, must be
    undefined as a macro at every member gap of its parent. Those are
    the two forms produced by the current view. The refusal is
    `MacroStateDiffers(name)` (`-layout:macro-state`).
  - Position-dependent macro expansions (PP3) refuse a cut or paste with
    `__COUNTER__`. A paste also refuses expansions of `__LINE__`, `__FILE__`,
    `__FILE_NAME__`, `__INCLUDE_LEVEL__` and `__TIMESTAMP__` outside verified
    safe function bodies (`__BASE_FILE__` names the translation unit's main
    file and is position-invariant across edits within the unit). A verified
    safe function body is a braced `{ … }` body of a non-local, non-lambda,
    non-`constexpr`, non-`consteval` (and non-escalated) function without a
    deduced (`auto` / `decltype(auto)`) return type and without any nested
    escaping or compile-time-asserting declaration (`friend`, `static_assert`,
    `consteval` block, block-scope function declaration, or block-scope
    `extern` variable). Inside a moved safe function body the resulting
    literal may vary, including when forwarded through a macro.
    Position-dependent tokens that reach directives, token pastes or an
    executed `_Pragma` can change preprocessing, and a kept (stationary)
    `__LINE__` expansion whose end lies strictly after a cut, paste or
    generated opening in its physical file can change line number (altering
    signatures, `constexpr` values, or diagnostics). The view refuses an edit
    that moves one of the preprocessing-sensitive uses or can shift or delete
    a kept use in its file, including uses reached through another inclusion
    of that file or across multiple destination openings. A stationary
    `__LINE__` strictly before all edits in its file (or in an unedited file)
    is unaffected. In addition, two verified-safe exemptions apply (WP-4177):
    1. A kept hazard is shielded from a cut, paste, or generated opening when
       an executed `#line` or GNU linemarker directive in the hazard's own
       file instance lies strictly after the edit (the cut's end or the
       destination's latest eligible paste gap before the hazard) and takes
       effect at or before the hazard's start, resetting the presumed line
       number before the hazard is reached (`#line __LINE__` itself is not
       shielded because its `__LINE__` precedes the reset's effective offset).
    2. A kept non-preprocessing `__LINE__` strictly after an edit (not
       overlapped by it) is exempted from the layout `PositionBuiltin` refusal
       when it lies inside a verified safe function body or inside a verified
       safe default function argument expression (a `ParmVar` default-argument
       expression of a non-local, non-lambda, non-`constexpr`, non-`consteval`,
       non-deduction-guide function without escaping or compile-time-asserting
       declarations; parameter types, default template arguments, NSDMIs,
       `constexpr` / `consteval` functions, deduced-return bodies, local-class
       friends, block-scope `extern` declarations, and preprocessing hazards
       remain refused). A non-constexpr body or default argument can still
       perform compile-time work (template instantiation, stateful friend
       injection, overload resolution, and `noexcept`) through which a shifted
       `__LINE__` changes a later declaration; this exemption is sound only
       because namespace-qualified lookup refuses named values in signatures
       (`Unanswerable`) and the friend view refuses templated candidates and
       named values (`-F:templated` / `-F:candidate`). Any future change that
       relaxes those refusals must revisit this exemption (pinned by negative
       twins in `ns_qual_lookup.rs` and `friend_view.rs`).
    It uses the whole outermost invocation range: `__LINE__` takes its end
    line, so an edit inside the invocation can shift the expansion even when
    its start precedes the edit. A cut refuses if it overlaps a counter
    invocation in any inclusion. Deleting such an expansion affects the
    entire translation order, including later headers. A position-sensitive
    invocation spanning file instances leaves the physical-range proof
    unavailable. Compiler position-sensitive builtins (`__builtin_LINE()`,
    `__builtin_COLUMN()`, `__builtin_FILE()`, `__builtin_FILE_NAME()`,
    `__builtin_source_location()`, `std::source_location::current()`,
    default-argument and default-member-initializer call sites evaluating
    them, `std::meta::source_location_of`, `std::meta::exception`'s source
    location, and unnamed tags or lambdas whose presumed `file:line:col` is
    formatted into `__PRETTY_FUNCTION__` or
    `std::source_location::function_name()`) are likewise refused when
    moved or when a kept site follows any cut, paste, or generated
    namespace opening in the same physical file (including same-line edits
    that shift columns and repeated inclusions of the same file);
    `__PRETTY_FUNCTION__` itself is refused when moved into another
    namespace (kept ordinary uses without unnamed tags are unaffected).
    A compiler position-sensitive site that cannot be mapped to one file
    range (for example, a macro invocation spanning file instances) makes
    every non-empty view return `MacroStateUnknown`
    (`-layout:macro-state-unknown`), not `PositionBuiltin`.
    Sites strictly before every edit in their file, in unrelated files, or
    strictly behind an executed `#line` / GNU linemarker directive (which
    resets presumed line numbers and terminates with a newline before the
    site) are unaffected. For a global-namespace (`::`) destination, kept
    `__LINE__` uses inside verified safe bodies, verified safe default
    arguments, headers included inside a namespace, or blocks shielded by
    `#line` with no top-level gap between `#line` and the site are accepted,
    while top-level sites after an admissible `::` paste gap remain refused.
    The refusal for an affected expansion or compiler
    position builtin is `PositionBuiltin` (`-layout:position-builtin`).
  - A cut or paste without complete macro history returns
    `MacroStateUnknown` (`-layout:macro-state-unknown`). This includes
    views from continued or restored PCH prefixes and units with an
    imported declaration image. An empty view still reads the finished
    AST. With both the written-reference and declaration-extent tables
    enabled, kiln records a transient per-name event index and source
    intervals. It caches relevant names by extent and eligible epoch
    intervals by destination. The evidence is live-only and changes
    neither snapshot nor module-image formats.
    `Ast::macro_state_at` reads the original state of a name at a file
    position, returning `None` for unavailable positions or history.
    Definition identities can be compared within the AST.
  - Tag-set invariant (L-tag and L-kept). For every name a query reads,
    the namespaces and declarations of its tags must agree with the
    written program at every paste. The view checks this once per name,
    for direct lookup and for a written name it reads in a signature.
    Unknown placement or visibility causes `-layout:elaborated-tag`.
    An unqualified elaborated-type-specifier that could declare at
    namespace scope is recorded where sema finds or declares the tag
    ([basic.lookup.elab], [dcl.type.elab]). Each occurrence identifies
    its site (the outermost invocation for macro text), lookup name,
    namespace and found or declared entity. Block-scope occurrences do
    not affect namespace tags. The parser records this transient evidence
    with the written-reference and declaration-extent tables on.
    - A kept declaration made by a qualified out-of-line use is refused
      when its possible lookup changes and its lookup namespace differs
      from the recorded namespace of the tag.
    - **Moved text.** F requires a surviving ordinary declaration before
      the existing destination's first opening. It must come directly
      from the destination, an enclosing namespace or an inline namespace
      of either. A using-directive, using-declaration, hidden friend
      or declaration leaving with its carrier cannot witness F. In stage 0,
      the witness is a declaration of the original entity. D requires every
      declaration of the tag to move to the destination, no enclosing class
      with a base, and no competing type in any namespace on the enclosing
      chain, including inline sets and the
      transitive using-directive closure. Other functions and variables of
      the name are irrelevant to this type-only upper bound. Signature
      rule E1 also needs that bound when it uses F.
    - **Kept text.** A found type must have a surviving visible
      declaration and route. A use that declared a tag can lose that
      declaration if an edit brings a type with the same name onto its
      search chain before the use. An unaffected use before the edit
      front keeps its original decision. An unverified change to a base
      lookup can affect a kept use even when the edit touches a different
      name. The route check includes enclosing directives whose written
      names may bind differently after a namespace or namespace alias
      edit. The view refuses to read a carrier separately from a tag
      declaration it introduces.
  - Stage 0 uses position-independent L1 and treats a created
    destination's earliest opening as unknown. L1 can refuse a separate
    same-name namespace in a sibling inline namespace, and a created
    destination can refuse tags declared before its parent opens.
    These layout refinements and proof of earlier using-directive chains
    are deferred.
  - `add (ns, d)` makes `d` a member of `ns`: a declaration counts under
    its own name (an unscoped enumeration's enumerators and a
    namespace-scope anonymous union's members are added and removed as
    declarations of their own, below), hides `ns`'s closure like any own declaration, and
    is found through `ns`'s inline enclosing namespaces and through
    directives reaching `ns`. The view does not say where an added
    declaration is inserted, so it has no place in the declaration order:
    a point-of-declaration check that meets one is refused (below). An
    added declaration whose entity has another declaration the view does
    not remove is a partial move (the pasted declaration would declare a
    different entity, or redeclare one elsewhere): a lookup that meets it
    is `Unanswerable(declaration)`. A template's explicit specializations
    and partial specializations (their written declarations) count as its
    declarations, and an explicit instantiation of it (no declaration the
    view could remove) always makes its move partial. A class template
    moves partially too when a member's explicit specialization written
    outside the class (`template<> void A<int>::m() {}`, which the view
    cannot remove), a member's explicit instantiation, a member template
    with explicit or partial specializations, or a written deduction
    guide of its namespace not in `remove` is left behind. A friend
    declaration, a block-scope `extern` declaration or a redeclaration in
    an `extern "C"` block elsewhere left behind is a partial move too
    (refused, though some such moves are well-formed). An explicit
    specialization or partial specialization in `add` is found only
    through its template: it is skipped when its template is added to the
    same namespace, and `Unanswerable(specialization)` for a lookup of
    its name there otherwise. An unscoped enumeration's enumerators, a
    namespace-scope anonymous union's members (the table's
    `IndirectField`s; the union's variable and class carry them) and a
    namespace-scope structured binding declaration's bindings (its
    unnamed variable carries them, [dcl.struct.bind]) are declared in
    the namespace with what carries them: a lookup that meets
    one removed without its carrier, or kept while its carrier is
    removed, is `Unanswerable(member)`; one of a member's name in a
    namespace its carrier is added to without it, or a member added
    without its carrier, is `Unanswerable(declaration added)`. Moved
    along, each is an added declaration like any other (the conflict
    test below included). A tuple-like binding's holding variable
    moves with its binding and takes no part in the conflict test.
    A class or enumeration first declared by an elaborated-type-specifier
    ([dcl.type.elab]/3, [basic.scope.pdecl]/7: `void f(struct E*);`
    declares `E` in `f`'s namespace) is carried the same way by the
    declarations whose extent contains the specifier (inside `extern
    "C"`/`export` blocks too; found by binary search in the namespace's
    member extents, §19): a lookup that meets such a class whose carrier
    is removed while a declaration of it stays, or which is removed
    without its carrier, is `Unanswerable(class)`; one of its name in a
    namespace a carrier is added to without it (or without another
    declaration of it) is `Unanswerable(declaration added)`. Moving the
    class with its carriers answers. An added declaration whose written
    unqualified class-key or type name (§18 `Type` references outside
    function bodies) names a class of a namespace that does not enclose
    the destination, which the destination may declare anew or find
    differently, is refused the same way; without the written-reference
    and extent tables, any class of the name in the unit refuses. An
    added class carries its friends into its new namespace
    ([namespace.memdef]/3: an unqualified friend is looked up in, or
    declares a member of, the innermost enclosing namespace). The view
    reads every declaration of the class (a class template's pattern),
    and of each class and class template nested in it, a nested class
    defined outside its class included, at most 64 deep; an added class
    nested deeper makes every lookup in its new namespace
    `Unanswerable(class)`. Carried are: friend functions and function
    templates of the class's namespace (a qualified friend naming it is
    counted as well, an over-refusal); friend classes, that is each
    unqualified `friend class-key identifier` that names a class of a
    namespace (not one found in a class scope: the class itself, a class
    enclosing the friend, a base's member) or declares one; and friends
    named by an unqualified template-id (`friend void g<>(int);`,
    `friend class D<int>;`, under the template's name; a friend read
    from a module image, whose written form is not carried, too). A
    lookup of a friend's name in the class's new namespace is
    `Unanswerable(friend's declaration or class)` when the friend may
    conflict with, or redeclare, a declaration there (the test below): a
    friend of a templated class (a class template, a partial
    specialization, or a class nested in one) may have dependent types
    and conflicts with any declaration of another entity; a friend
    class conflicts with any declaration of the name but a class (a
    template, a typedef, a variable or a function there make
    `friend class D;` ill-formed or refused; another class is befriended
    instead, and with none the friend declares one, which no qualified
    lookup finds); a friend named by a template-id is always refused (its
    template is looked up again from the new place). An elaborated
    friend the view cannot name makes every lookup there refused. The
    friends themselves are never found. A class with a member declared
    outside it (`void C::m() {}`, `struct C::D {...};`, `int C::v;`, in
    any namespace) is a partial move: those declarations stay behind
    (the view cannot move a class member), where the move makes them
    ill-formed. An added
    declaration that may conflict with, or redeclare, a declaration of its
    name in its new namespace is `Unanswerable(declaration)` too: an own
    entry there (hidden friends included, a using-declaration's shadows as
    its set in the view), a namespace the view puts there, another
    `add` there, from any namespace (a using-declaration's set may have
    grown since they stood together; another added using-declaration
    counts by its set recomputed there, and always when the declaration
    checked is a using-declaration too or two using-declarations of the
    name are added there), or a friend an added class carries there. Two
    declarations of different entities may
    conflict unless both are functions without C language linkage whose
    parameter-type-lists (or `...`) differ, or one is a function and the
    other a function template ([basic.scope.scope]/4), or one is a class
    or enumeration (not a template or specialization) and the other a
    variable, function, function template or enumerator (the type is
    hidden, [basic.scope.hiding]/2); a typedef of the same type, a class
    template and the rest are refused. A function is compared by its
    parameter-type-list only when it is *stable* where it stands in the
    view, both functions of a pair; otherwise it may conflict with any
    other entity of its name. Stability is decided by default denial
    (`View::stable`). The *edit front* is the first declaration (in
    declaration order) the view removes or the first opening of a
    namespace it adds to (the start of the unit when it creates or
    re-homes a namespace). *ΔNames* is every name the view adds or
    removes anywhere: an added or removed declaration's own name and the
    names it carries (an unscoped enumeration's enumerators, a
    using-declaration's shadows', the classes its
    elaborated-type-specifiers declare or, for an added declaration, may
    declare anew in its new namespace), or every name when the view
    creates or re-homes a namespace, adds or removes a using-directive or
    namespace alias, or moves a declaration whose carried names are not
    known. A deduction guide added or removed puts its template's name
    in ΔNames (it changes what the name deduces). A declaration's
    signature is its declaration outside a
    function body and default arguments ([dcl.fct]/5), with the
    base-specifiers of the classes around it.
    A declaration is stable when one of these holds, and unstable
    otherwise:
    - R0, frozen prefix: a declaration the view does not move that
      precedes the edit front (nothing before the first edit can bind
      differently).
    - After the front (kept) or moved: a function or typedef (a function
      template is not: its template-head also decides redeclaration)
      whose signature passes table B, rule K, the elaborated rule E2,
      and, for each written reference of its signature (outside a
      function body and default arguments), table A. A missing
      written-reference table or extent, or a nesting deeper than 64,
      makes it unstable.

    Two properties of a type entity are kept apart. *ID*: the name
    binds to the same entity in every program the view stands for, and
    that entity's identity does not depend on the move. *CONTENT*: a
    lookup into a class (its members, bases, in-class
    using-declarations, and for a specialization its instantiation)
    finds the same member. A class used as a type needs ID; a class used
    as a qualifier needs ID for itself and CONTENT for the name after
    it. Every row is matched exhaustively, by role and lookup kind and
    then by entity kind: no arm accepts by default.

    Table A, written names (`role`, `how`, §18.7.2). *Bind*: a kept
    declaration's name, and a moved one's qualified name, is not in
    ΔNames; a moved declaration's unqualified name finds, at its new
    place, the only entity of its name on the chain of its new
    namespace and each namespace enclosing it in the view (their own
    sets, the namespaces their using-directives nominate included), or
    is a direct member of a class around it (rule K).

    | role | how | rule |
    |---|---|---|
    | `Type`, `Template` | `Unqualified`, `Qualified` | Bind, then ID by entity: a class or enumeration not (in) a specialization or template; a typedef or alias declaration stable where it stands; a class template by rule T; a using-declaration's shadow by its target. Anything else (variables, enumerators, functions, alias templates, concepts) is unstable. |
    | `Nns` naming a namespace or alias | `Unqualified`, `Qualified` | Bind. |
    | `Nns` naming a class, a typedef of one, or a template-id | `Unqualified`, `Qualified` | Bind and ID, and CONTENT for the member the next component finds: (C1) the qualifier class's definition and the member found both precede the front and neither is moved; or (C2) the class is neither templated nor (in) a specialization, and the member found is a class or enumeration declared directly in its body (no using-declaration). A specialization instantiated after the front fails C1 by the member's index. |
    | `Type`, `Nns`, `Elaborated` | `Injected` | Accept arm *injected-own* (tally `+A:injected-own`), with exactly these preconditions: the name is unqualified; it is written inside the definition of the class it names (a class around the declaration); that class is not (in) a specialization; rule K holds for the declaration. It is then found in class scope, before any namespace, wherever the class goes, and names the class (ID). Every other injected-class-name (a base's, a class template's, a qualified one) is refused by rule *injected* (`-A:injected`). |
    | `Elaborated`, or a `Type` written with a class-key or `enum` | `Unqualified` | (E1) The shared tag-set proof applies. For a moved use, either F supplies the original type before every paste and the type-only upper bound excludes competing types, or D accounts for the tag at the destination. |
    | `Elaborated` | `Qualified` | As a qualified `Type`. |
    | `Expr`, `Member`, `Base`, `MemInit`, `Concept`, `Operator`, `UdSuffix`, `Designator`, `Label`, `UsingDecl`, `UsingDirective`, `NamespaceAlias`, `SpecTarget`, `Redecl` | `Unqualified`, `Qualified` | Unstable (an operand, a constraint, a base read through rule K, or not a signature). |
    | any | `None`, `Member`, `Adl`, `Both`, `Builtin` | Unstable; a builtin name without an entity is skipped. A qualifier through a `decltype`, a splice or a member access is unstable. |

    A name the declaration itself declares (its declarator-id, a
    parameter, a template parameter) is skipped. E2: an
    elaborated-type-specifier that declares its class (`void f(struct
    S*);`: written elsewhere it may name an existing class instead,
    [basic.lookup.elab]), a class-specifier inside the declaration, or a
    class of its namespace with no extent: stable only by R0. For a
    friend view (`FriendView`, §23.8), a non-macro declaring
    elaborated-type-specifier still passes E2 when the declared name is
    not in ΔNames (outside the friend's own moved carrier), every
    enclosing class has no base or has passed rule K′ (and holds no
    direct member or injected-class-name of that name), and no other
    namespace-scope declaration, redeclaration, or elaborated use of the
    tag exists in P′.

    Table B, type forms (the written types, sugar included, never the
    canonical type: a function's parameter types as written, a
    typedef's aliased type). Builtin, cv, pointer, reference, array
    without a bound, parenthesized, function without `noexcept(expr)`,
    member pointer, elaborated with a namespace or type prefix,
    template-id: walk the children. A *value*: a non-type template
    argument anywhere in a written template-id (a nested-name prefix
    included: `W<sizeof(S)>::Inner`), an array bound, `noexcept(expr)`,
    a bit-precise or vector width, a class or enumeration reached
    without its template-id sugar that is (or is a member of) a
    specialization; `sizeof`, `alignof` and `noexcept` operands live
    there. A value makes the declaration unstable when its signature
    writes any name with an entity (`sizeof(S)` reads `S`'s
    definition). An operand (`decltype`, `typeof(expr)`, a splice, a
    pack index), a placeholder (`auto`, a deduced class template), a
    dependent form or any form the walk does not handle makes it
    unstable: what the operand reads (a deduction guide, an overload)
    has no written reference to check.

    Table C, implicit inputs (no written reference; one rule each):

    | input | carried by | rule |
    |---|---|---|
    | T: default template arguments | a template-id of a class template | Every declaration of the template precedes the front (none is moved: a later redeclaration may add a default whose names bind differently), and each default argument is identity-only: built from the template's own parameters, builtins, cv, pointers, references and template-ids of class templates (rule T again), with namespace qualifiers only. No member after `::`, no value, no operand, no alias template (`allocator<T>`, `char_traits<C>`, `default_delete<T>` pass; `sizeof`, `typename X<T>::type`, `decltype(...)` do not). The specialization's identity is then a function of the written arguments' ID. |
    | specialization content | a class qualifier | CONTENT C1 only. |
    | values, operands | table B | Unstable, as table B says. |
    | K: class-scope lookup (K′) | a declaration written inside a class (a friend a moved class carries, or the first component of a non-global `as_if` path) | Each class around it, out to its namespace (through `extern` and `export` blocks only), is not templated, not (in) a specialization, and completely defined; else `-C:K`. With no base-specifier nothing changes. When any class around it has base-specifiers, every checked unqualified name `n` (and each base-specifier in the hierarchy) must satisfy all four conditions, else unstable: (1) `-C:K-base-name`: each base-specifier of the class and of every class or pattern in its hierarchy `H` is a plain class name or a template-id of a class template with namespace qualifiers only (no typedef, alias template, or class qualifier), and for any class/pattern not frozen before the edit front its `RefRole::Base` row and namespace qualifier chain pass table A's *Bind* (template arguments are not read); (2) `-C:K-base-open`: the closed hierarchy `H` (each concrete base class; for a class-template base, its primary pattern and every partial and explicit specialization in the unit; transitively their bases, a dependent base counting only as a template-id of a known class template) is complete, contains no template-parameter, dependent-member, pack-expansion, `decltype`, or splice base, no node with a dependent `using` (`UnresolvedUsingValue`, `UnresolvedUsingTypename`) or `using enum` (`UsingEnum`), and stays within 64 inheritance levels and 256 nodes; (3) `-C:K-using`: `n` does not bind to a `using`-declaration or `using`-shadow member of any class around the declaration; (4) `-C:K-base-found`: no node of `H` has a `lookup_local` entry for `n`, and `n` is not the name of any class or owning class template in `H` (injected-class-names). When all four hold, tally `+C:K-bases`; a name then binds to a direct member of such a class (including its own injected-class-name) or goes to the namespace rules. |
    | declaring effect of an elaborated-type-specifier | table A, `Elaborated` | E1, E2, with the carrier rule and ΔNames. |
    | template-head, constraints | a function template | Unstable after the front. |
    | alias template substitution | an alias template | Unstable. |
    | parameter type adjustment | decay, top-level cv | A function of the written type's identity: nothing to check. |

    The functions (and function templates) a namespace's table holds
    under the name are grouped into entities as in the unit only when
    they stay put: with two or more of their declarations left in the
    view (redeclarations included, C language linkage aside), each must
    be stable where it stands, else the lookup reaching that namespace
    is `Unanswerable(the first one that is not)`. Two or more
    declarations of one function the view adds to one namespace stay one
    entity only when each is stable there, else
    `Unanswerable(the first one that is not)`: `void g(struct B2*);
    typedef B2 Base; void g(Base*);` with both `g` moved away from that
    `Base` declares two. `void f(W<int>); void
    f(decltype(W(0)));` redeclare one entity while `W` is `::W`; with a
    class template `W` and a guide moved in before them, they declare
    two. Memoized per `(namespace, name)`.

    Route uniqueness: the program the view stands for orders an added
    (moved or added) using-declaration or using-directive against the
    kept ones by where the text is pasted, so which route reaches an
    entity can depend on the paste. When an entity of the result is
    reached by two or more routes and one of them uses an added edge,
    the lookup is `Unanswerable(that added declaration)`. A route is a
    holding in a namespace's own set (declared there, through an inline
    namespace, through a using-declaration: each distinct one counts),
    times the routes to that namespace through the using-directive
    closure: a namespace with two incoming directives from the
    namespaces the walk expands (two in one namespace nominating it
    included), or reached from such a namespace, has several. An edge
    is added when the view adds its using-declaration or
    using-directive, or its namespace joins an inline set only in the
    view; a route through an added edge stays added transitively. The
    route that is the only one is answered. Applied to the query's own
    lookup, not to a using-declaration's recomputation (which reports a
    set, not a route). `void g(char); namespace A { using ::g; }
    namespace B { using ::g; }` with `A`'s using-declaration moved to
    `B`: `B`'s lookup of `g` is refused (pasted first, the moved one is
    the route).

    Completeness grows only by adding one accept arm per change, with
    its proof, its generator carrier and a live negative twin (a fixed
    case whose plain lookup really differs between P and P′, which the
    view refuses), never by removing a hazard. A widening of an
    existing arm (the injected-class-name of a class template or of a
    class with bases, a qualified use) stays a refusal until it is its
    own arm with that evidence. A refusal is expected to
    be retried through an exact path that reparses the moved program
    (WP-3994; no API yet). A block-scope `extern` declaration of the name whose
    innermost enclosing namespace is the new one counts as a declaration
    there and conflicts with any other entity (it is not compared). A
    lookup of a name that a block-scope function or `extern` variable
    declaration inside an added declaration declares is
    `Unanswerable(the added declaration)`: it binds the name in the new
    namespace ([dcl.meaning.general]/3.5), which the view does not
    check. A
    `UsingDirective` adds its directive to `ns` (its target is the
    nominated namespace; an alias resolves). A
    `Using`, `UsingEnum` or one of their shadows (which stands for its
    using-declaration) adds the using-declaration, `at` = `ns`. A
    `NamespaceAlias` is found under its name and `resolve_ns_path`
    follows it. `add`s are never removed.
  - `remove (ns, d)` drops declaration `d` from `ns`: the entity stays a
    member while an ordinary declaration of it there (not a friend
    declaration, not a block-scope `extern`) is left, so removing a
    friend declaration keeps the namespace-scope one, removing the
    namespace-scope one leaves a hidden friend (not found), and moving an
    entity declared twice removes both declarations. A remaining
    declaration is reported in place of a removed one. `ns` must be the
    namespace `d` is a member of past `extern "C"`/`export` blocks (for a
    shadow, its using-declaration's); any other namespace, such as the
    enclosing namespace of the inline namespace that declares `d`, is
    `NotAMember` (an inline namespace's members are removed from the
    inline namespace, and so from its enclosing ones). Scoping matters for one entity declared
    in two namespaces (`extern "C"` functions): removing `a::f` keeps
    `b::f`. Removing a `Using` or one of its shadows removes the
    using-declaration; removing a `UsingDirective` drops that directive
    (the namespace still nominates the target if another directive of it
    does).
  - **Using-declarations are recomputed.** Under a non-empty view each
    using-declaration found brings in a qualified lookup of its
    using-declarator's name in the namespace its qualifier named in the
    unit (identity kept under re-homing; `::` is the translation unit),
    by this same rule under the same view, recursively
    (`NsUsingSet::Recomputed`), seeing only what precedes the
    using-declaration ([namespace.udecl]/11), the rule the unit's
    shadows follow: a declaration counts when an ordinary declaration of
    its entity in that namespace (not a friend declaration, not a
    block-scope `extern`) comes before the using-declaration in the
    unit's declaration order, a using-directive when it does. So an
    unrelated view gives the plain answer, one declared after it is not
    brought in, and a removed target is not. An added declaration or
    using-directive met by the recomputation, an added using-declaration
    itself, and a re-homing that moves one of a declaration and the
    using-declaration (inside a re-homed namespace) without the other
    leave the order unknown: the set is refused (`NotRecomputed`), never
    guessed. An added using-declaration (moved into real namespace `t`)
    is recomputed with no point of declaration and is exact when every
    place in `t` gives the same set: its qualifier still names the same
    namespace written anywhere in `t` (each component, looked up with
    only the declarations and using-directives that precede `t`'s first
    declaration, finds exactly the namespace or alias it found in the
    unit: the first one, unless after `::`, only when no namespace from
    `t` out to the translation unit declares its name nor does any
    namespace their using-directives, or the translation unit's,
    nominate, transitively; it is then looked up in the translation
    unit, each later one in the namespace before it), `t` is not inside a re-homed namespace, the lookup meets no added
    declaration or using-directive and none inside a re-homed namespace,
    and every declaration and using-directive it reads (nested
    recomputations included) precedes `t`'s first declaration, and
    nothing it brings in may conflict with a declaration of its name in
    `t`, before or after ([namespace.udecl]/14; the test of added
    declarations above); otherwise `NotRecomputed`. Each
    declaration brought in is reported as the declaration the unit's
    shadow names (unless the view removes that declaration), else its
    latest declaration before the using-declaration that the view keeps;
    for an added using-declaration, its latest declaration before `t`'s
    first declaration, and an entity redeclared between `t`'s first and
    last openings is `Unanswerable(that declaration)`. The unit's lookup
    table keeps one shadow per entity: when the view removes it with its
    using-declaration, another using-declaration of the same namespace
    naming that entity (`using ::g; using ::g;`) still brings it in. A using-declaration whose set becomes empty makes
    the program ill-formed ([namespace.udecl]/1): the lookup that reaches
    it is `NsViewError::UsingNamesNothing(using-declaration)`, also
    through other using-declarations. When the set cannot be recomputed
    exactly, the unit's shadows are reported flagged
    `NsUsingSet::NotRecomputed`: a `using enum`, an enumeration or class
    qualifier; a qualifier whose written name the view may change (below);
    an order the view leaves unknown (above); a recomputation that
    reaches a refused using-declaration (the flag propagates outward) or
    a refused directive, or finds a namespace;
    recomputations nested past 64 deep. Recomputations are cached per
    query, so diamonds of using-declarations cost one recomputation each.
  - **Written names are not re-resolved in place.** The namespace names
    written in using-directives and using-declarations were resolved in
    the unit; kiln does not redo that lookup under the view, it checks
    whether the view may change it, and refuses then. An added
    using-directive or using-declaration is written somewhere new: its
    name is looked up again from the new namespace, on the unit (not
    under the view), component by component with only what precedes the
    new namespace's first declaration, or is that declaration (a
    namespace's name is declared at its opening, so `namespace X {
    namespace AX = X; }` is answered), the rule for added
    using-declarations above; it must name what it named in the unit,
    and the test of whether the view may change the written name (below)
    applies on top. Otherwise, or when the name is not known, the
    namespace is a new one, or it is inside a re-homed namespace, the
    directive is `Unanswerable(directive)` (an implicit directive writes
    no name and is kept). A namespace alias's target is
    a written name too: `resolve_ns_path` following an alias, and an
    alias given as a namespace position (the query, a parent, an `add`
    or `remove` namespace), are `Unanswerable(alias)` when the view may
    change its written target (the test below), or adds the alias where
    the target as written does not name the same namespace (the
    positional test above). A `remove` in any namespace, not only at
    either end of a move, is seen by every lookup that reaches it. The written name of a
    using-declaration is its nested-name-specifier (always known); a
    using-directive's comes from the written-reference table (§18), found
    through the declaration-extent table (§19) entry of the directive's
    name, so it is known only when both tables were on (an unnamed
    namespace's implicit directive writes nothing). The view may change a
    known written name when it creates or re-homes a namespace, or adds
    or removes a declaration (any kind, a using-declaration by its
    shadows' names too), named like a component; adds or removes a
    using-directive nominating a namespace in which a component's name
    is found (nested-name-specifier lookup, in the unit); re-homes a
    namespace that encloses the directive or using-declaration (lexically
    or semantically) when the first component is unqualified (the scopes
    its unqualified lookup searches move); re-homes a namespace that
    holds, itself or in a nested namespace (4096 checked, else assumed),
    a namespace whose own set, inline set or nominated namespaces find a
    component's name in the unit (what it contributes moves with it: an
    inline set, and where a using-directive's names appear,
    [namespace.udir]/2); or may change an alias component's own written
    target (followed 16 deep). Any other re-homing leaves the written
    name as it is, so `using namespace std;` and `using std::swap;` are
    answered under a re-homing unrelated to `std`. An unknown
    written name may change under any view that creates or re-homes a
    namespace, or adds or removes an alias, a type, a using-declaration
    or a using-directive. A lookup that walks a directive whose written
    name may change is `NsViewError::Unanswerable(directive)`; a
    using-declaration's set is `NotRecomputed`. Moving functions and
    variables refuses only as stated above: a possible conflict or
    redeclaration in the new namespace (with a friend a moved class
    carries there too), a partial move, a variable moved apart from the
    anonymous union members or structured bindings it carries, or a
    point-of-declaration check (a using-declaration recomputed with a
    bound, or one added) that meets the added declaration, whose place
    in the declaration order the view does not give.
  - **Cost.** A lookup under a view costs time linear in the size of
    `add` and `remove` plus the declarations of the name it looks up
    and the namespaces it walks, apart from the using-declaration
    recomputations it meets: `add` and `remove` are indexed once per
    query (by namespace, by namespace and entity, by namespace and
    name, the friends added classes carry by namespace and name, in one
    walk of their declarations, and the names they declare for the
    written-name checks), so each walked namespace reads only its own
    adds, and of those only the ones a lookup of the name must read:
    each namespace's adds are indexed once per query by their own names
    (a using-declaration's shadows' too) and the names they may carry
    or declare (an unscoped enumeration's enumerators, the classes their
    elaborated-type-specifiers declare, the classes they name; an add
    whose carried names are not known, such as an unnamed variable or
    one without an extent, is read for every name). The stability check
    (`View::stable`) reads the names a signature writes from positional
    indexes of the written-reference table (unqualified, qualified and
    base-specifier entries) and its parameter types' structure, ΔNames
    and the edit front once per query, and, per name and namespace, the
    namespaces from a moved declaration's destination out; each answer
    is cached per query. The conflict test keys
    what a namespace declares under the name by parameter-type-list
    (functions without C language linkage), function template or other,
    once per query and name, so n overloads moved together cost O(n)
    per lookup of their name; a using-declaration's set there is keyed
    the same way, so two sets of n compare in O(n). The written-name check of each directive
    or using-declaration met also asks whether a namespace the added and
    removed using-directives nominate finds a component's name, once per
    name and query: the lookups run only when a namespace those reach
    (through using-directives and inline namespaces) has a table entry
    for the name, found by probing each table until the probes exceed
    the unit's table count, then from one scan of its keys
    (`LookupTables::keys`), so n directives moved together cost O(n)
    plus at most that scan per lookup (the closure walk's visited set is
    hashed past 32 namespaces, and the per-query caches and the
    written-reference index are hashed too). The walk keeps each
    namespace's parent and first directive in hash maps, and the
    directive naming a target is found from a per-namespace index of its
    directives by target, built once per query, so n directives cost
    O(n), not O(n^2). The scaling tests count work units
    (`ns_lookup::view_steps`: each own set read, each add read there,
    each declaration the conflict test puts or compares, each written
    name and type node the stability check reads) rather than wall
    time. The elaborated-class checks read each lexical
    context's member extents sorted once per query, a class's carriers
    by binary search, and the unqualified class names written in an
    added declaration from an index of the written-reference table by
    name; the block-scope `extern` declarations are indexed by namespace
    and name in one scan of the unit, once per query that needs them.
  - A move is an `add` at the destination plus a scoped `remove` at the
    source. To move an entity, list every declaration of it in `remove`
    and the moved ones in `add`; a partial move is refused; a move into a namespace that does not exist is a `new_ns`
    plus the move (`legacy => acme`: `new_ns [acme in ::]`, `rehome_ns
    [(legacy::a, New(0))]`, `add`/`remove` for `legacy`'s other members).
  - **Errors** (`NsViewError`, checked before any lookup): a `DeclId`
    past the unit (`NoSuchDecl`), a `New` index past `new_ns`
    (`NoSuchNewNs`), a namespace position (the query, a parent, an `add`
    or `remove` namespace) naming a declaration that is not a namespace,
    alias or the translation unit (`NotANamespace`), a `rehome_ns` entry
    that is not a `Namespace` declaration (`RehomeNotNamespace`), a
    `Namespace` declaration, or an `extern "C"` or `export` block
    (`LinkageSpec`, `Export`), in `add` or `remove`
    (`NamespaceInAddRemove`: use `rehome_ns`, or list the block's
    members), a `remove` naming a namespace the declaration is
    not a member of (`NotAMember`), a cycle in the view's namespace tree
    (`ParentCycle`). Then, while answering: `Unanswerable` and
    `UsingNamesNothing` above.
- **`resolve_ns_path(ast, cf, from, path)`** names a namespace under the
  view: each component is looked up in the current namespace with the
  rule above, as a nested-name-specifier ([basic.lookup.qual.general]/1:
  only namespaces, aliases and types are considered, so a function or
  variable of the same name neither answers nor hides), following
  aliases. `Ok(None)` when a component finds nothing, a type, or two
  different namespaces; an empty path is `from`. A refusal met on the
  way is the error.
- **`ns_closure(ast, ns, cf)`** lists the namespaces a lookup in `ns`
  walks when nothing stops it: `ns`'s whole using-directive closure, `ns`
  excluded, breadth first, each with its path (the same shortest-chain
  rule as `Directive`).
- **Shared with sema.** The closure walk is
  `ns_lookup::walk_closure(start, order, edges, visit)`, generic over the
  namespace representation; sema's qualified lookup
  (`Sema::lookup_qualified_walk`) calls it through
  `walk_using_directive_closure` depth first with its own per-namespace
  acceptance (lookup kind filter), the query breadth first over the
  view. Both
  visit the same set of namespaces. The visited set is a list up to 32
  namespaces and a hash set past it.
- **Cost.** Computed from the existing tables (`lookup_local`,
  `using_dirs`, `inline_children`, member lists); nothing is stored, no
  per-declaration memory. Finding `directive` scans the member lists of
  `N`'s reopenings once per distinct `path[0]`; a non-empty view reads
  each walked namespace's directive declarations from its member lists
  instead of `using_dirs`, once per namespace per query (cached in the
  query). A recomputed using-declaration costs one nested lookup, once
  per query. Checking a directive's written name reads an index of the
  written-reference table's directive and alias entries, built by the
  first view that needs it (one scan) and shared by later queries on
  the unit (a query builds its own if the table has grown since); each
  written name is checked once per query, a re-homing by a walk of the
  re-homed namespace's subtree. The paths are built incrementally (each
  namespace's path extends its parent's), so the cost is linear in the
  size of the output.
- Tests: `crates/kiln_parse/tests/ns_qual_lookup.rs` (own declarations
  over reopenings; nested inline namespaces and one reopened non-inline;
  a three-directive chain with a cycle; own name hides the closure; two
  chains to one declaration; using-declarations; hidden friend; an
  operator-function-id; unnamed namespaces; a block-scope directive;
  counterfactual add, scoped remove and move; a destination namespace
  that does not exist (`legacy => acme`); new and re-homed inline
  namespaces, nested ones included; added and removed using-directives,
  using-declarations, shadows and aliases; a using-declaration recomputed
  (an overload removed), refused when the recomputation meets an added
  declaration (`to_s` moved from after the using-declaration to the
  namespace it names, in source order), an added using-directive, an
  added using-declaration or a re-homing moving a declaration relative to
  it; per-declaration removal (a friend declaration, a namespace-scope
  one, one of two redeclarations); a partial move (only a definition)
  refused, the full move answered, the remaining declaration reported;
  an added `using std::swap;` exact, and refused for each failed
  condition (the first component redeclared in the new namespace or
  nominated at the translation unit, an added declaration met, a later
  declaration of the name); its qualifier looked up from the new
  namespace by position (an alias declared after it, unqualified and
  after `::`; a component declared in a later reopening; a component made
  ambiguous by a later inline namespace: refused; a namespace reopened
  later: answered); a conflict with the new namespace's function of the
  same parameter-type-list (before and after) or variable refused,
  another overload answered; a function moved next to one of the same
  parameter-type-list, a class next to its declaration, or a function
  next to a using-declaration bringing such a one in, refused, another
  overload answered; a shadow whose declaration is removed reporting
  the one left; a function template moved without its explicit
  specialization or with an explicit instantiation refused, with the
  specialization answered, moved with it answered, moved alone refused;
  a using-declaration moved with an overload from its namespace
  (answered, refused once the named namespace gained a clashing
  overload); an added using-directive's written name looked up from its
  new namespace (a nearer namespace of the name, one a directive there
  makes visible, an alias declared after it: refused; the same
  namespace, and after `::`: answered; a namespace declared after the
  destination: refused); an unscoped enumeration and an anonymous union
  moved without their members (refused at both ends), with them
  (answered), an enumerator alone and one into a namespace with a
  function of its name (refused); a removal in a third namespace seen
  through a directive, a using-declaration (recomputed; emptied: an
  error) and an alias on a qualifier (refused); a namespace or alias
  added under a component's name (a using-declaration's qualifier and a
  using-directive's name refused; an alias's target followed by
  `resolve_ns_path` or given as the namespace refused, an unrelated new
  namespace answered; an alias moved where the target names another
  namespace refused); an alias moved into the namespace it names
  (answered); a directive moved into a namespace declared before its
  target (refused); a move of 4,000 enumerators and 16,000 functions
  whose lookup stays within a constant factor of the same move without
  enumerators (linear cost); a class moved with a friend that conflicts
  in its new namespace (return type, a second definition, a friend
  redeclaring a function of the old namespace, a nested class's friend,
  a friend function template, against an added declaration and another
  moved class's friend: refused; another parameter-type-list and no
  declaration there: answered); a friend of a class template, of a
  member class template (against a return type and a definition), of a
  nested class defined outside its class (refused); a member defined
  outside its class (function, nested class, static data member, a
  nested class's function, a class template's function: the class
  refused; members defined inside: answered); a `friend class D;`
  against a class template, a typedef (refused), another class, none,
  and one found in the class (answered); a friend template-id
  (refused); friends 10 deep (refused against a function there;
  others answered) and a class nested 70 deep (refused); a namespace
  re-homed or created where its new parent (or an inline namespace
  there) declares a namespace or variable of its name, or beside another
  of the same name (refused); an unnamed namespace re-homed or created
  (refused); a class, function, variable, typedef or class template
  moved without the class its elaborated-type-specifier declares (a
  member's, a friend's, inside `extern "C++"`: refused at both ends),
  with it (answered), and one naming an existing class of the old
  namespace (refused) or a global class, or naming it in a function
  body (answered); a class template moved without a member explicit
  specialization, member explicit instantiation, member template
  specialization or deduction guide left behind (refused), with the
  guide (answered); a block-scope `extern` of the moved name in the
  destination, in a function or a member function, of either
  signature (refused) and of another name (answered); a class moved
  beside a variable, function or enumerator of its name and a variable
  beside a class (answered), a class beside a typedef or an
  enumeration, a class template beside a variable and a function
  template beside an enumerator (refused); a lookup through a star and
  a chain of 1,000, 2,000 and 4,000 directives (linear cost) and an
  `ns_closure` of such a chain (bounded by its output's size); a
  structured
  binding declaration moved
  without its bindings, a binding without it (refused at both ends) and
  all together, tuple-like too (answered); 1,000, 2,000 and 4,000
  using-directives moved together (linear cost); 2,000 overloads moved
  together against 500 (four times the work units), and a moved
  using-declaration of 2,000 overloads beside another against 500 (the
  same); a lookup walking
  1,000 using-directives with 4,000 adds against 1,000 (the same work
  units: each namespace reads its own adds); a function moved next to an
  overload whose parameter types it shares only after the move (a class
  or typedef of the same name nearer the destination, a qualifier's
  namespace there, a constant in an array bound, a type through a
  using-directive, the other overload moved too, a moved class's
  friend, a destination function `f(S)` once `S` and `f(T)` move in, a
  moved typedef, alias chain, constant, reference variable, function
  typedef or alias template whose own names read differently, a
  typedef reached by a qualified name, a parameter written with
  `decltype` (a removed deduction guide making it the moved function's
  type, a parameter's type): refused, or one function) and
  with names that read the same (a type of an enclosing namespace, a
  `::`-qualified, a class through a
  using-directive of the unit, a default argument calling a function:
  answered); two functions of the destination that redeclare one
  entity until a class template and its guide move in before them
  (refused); a value in a written nested-name prefix
  (`W<sizeof(S)>::Inner`, a class or an enumeration member: refused); a
  moved using-declaration beside the destination's own (in it, in its
  inline namespace, through a third namespace's directive) and a moved
  directive reaching a namespace a kept one reaches (refused), and one
  reaching a namespace only it reaches (answered); a namespace's own `using ::f;` beside `f`'s declaration
  (`Own`); two using-declarations of one entity, either moved out (the
  other still brings it in); a moved using-declaration naming an
  entity redeclared before the destination (its latest declaration) or
  between its openings (refused or flagged); a block-scope `extern` moved with its function, or in the
  destination (refused); the differential harness on every view test
  above, on a fixed-seed generator (1,000 units; 2,500 for each of six
  seeds with `KILN_NSQ_GEN_FULL=1`; `KILN_NSQ_SEED` picks one; every
  generated declaration carries a unique comment token, and a
  using-declaration or directive taken is keyed by its ordinal among
  those written alike), built from gadgets (each a meaning a move can
  change: a shadowing typedef or class, an array size read by
  `sizeof`, a specialization selected by a value, `Cond<...>::type`, an
  argument-dependent `probe`, a tag declared or named, a deduction
  guide) reached through carriers (one per row of tables A to C: a
  terminal name, namespace and class qualifiers, inherited and typedef
  members, injected names, in-class using-declarations, typedef and
  alias chains, bases, template arguments and defaults, member
  pointers, array bounds, `noexcept(expr)`, elaborated specifiers,
  nested classes and enumerations, friends in classes with and without
  bases, a template redeclared after the front with a default),
  well-formed by construction (the published rejection rate counts
  generated sources kiln rejects, under 30%; separately, about 25% of
  the moved programs the harness writes are ill-formed or unspellable
  and skipped); members moved, removed only or left; every name looked
  up in the source, the destination and the unit. WP-4032 stage 0
  compares the start and end of every opening, with independent placement
  choices for different destinations. The harness writes created namespaces
  and cuts and pastes a tag with its carrier as one extent. Gadgets cover
  inline parents, collisions with later openings, nested new parents,
  moved elaborated uses, moved carriers, competing outer tags, both
  kept-use decisions, and an unrelated macro in a moved function body. A negative regression for L1 checks that a real later
  opening extends the namespace created under its inline child. A test-only tally
  (`view_tally`) names the accept arm of each stable answer and the
  rule of each refusal; the harness prints both. The default run (in
  CI: one seed, 1,000 units) must hit every accept arm at least 10
  times with a matched answer and every gated refusal rule at least
  once; the full run (`KILN_NSQ_GEN_FULL=1`, six seeds of 2,500 units,
  at least 50 hits per accept arm) is the check before landing a
  change to the stability test. A negative twin per refusing
  rule of tables A to C (a fixed case the view refuses by that rule,
  its gadget asserted live: the moved program's entity count differs
  from what the written types give), the earlier review repros, and a
  completeness corpus that must answer (library-style parameters
  declared before the edit, `std::string` and `std::vector<int>`
  shaped; a class moved with its functions; a class through the unit's
  using-directive; a lookup the move makes ambiguous; a direct nested
  class through its class after the front; an elaborated specifier
  naming a class of the prefix; a base-less class moved with its
  hidden friend and a namespace `operator<<`; `std::vector<S>` and
  `std::unique_ptr<S>` with `S` moved along); `ns_closure` under a
  view refusing a closure whose routes the move reorders; an `extern "C"`
  block in `add` and `remove` (an error) and its member moved
  (answered); a `using enum` flagged
  and the flag propagated through another using-declaration; an emptied
  using-declaration (directly and through another) an error; the
  point-of-declaration rule (a later overload, a hidden friend
  redeclared later, a later redeclaration); the depth bound and a
  40-deep diamond; written names checked with and without the
  written-reference table (a new namespace, an added alias, a re-homing,
  `::`-qualified, a function move); re-homings under `using namespace
  std;` and `using std::swap;` (unrelated: answered; an inline namespace
  declaring `std` moved in, the enclosing namespace moved: refused); the directive-declaration path with
  an unnamed namespace and `extern "C++"`; `extern "C"` scoped removal; a
  removal from the wrong namespace; every other `NsViewError`, parent
  cycles included; `resolve_ns_path`; `ns_closure`; every plain query
  also under an unrelated view, which must give the same answer), each
  plain case cross-checked with clang++-19 on the equivalent `N::name`.

##### Designator lookup on the finished unit (WP-3872)

`kiln_driver::designator_lookup(&FrontEnd, &str, DesignatorOptions)`
accepts a C++ qualified declarator-id, including a leading `::`, with an
optional parameter-declaration-clause and member cv/ref qualifiers. It
returns the first declaration of each designated entity as a `DeclId` in
the original AST, ordered by creation. The C++ parser resolves the
qualifier and reads types in the nominated scope. A `decltype`-specifier
is invalid as a declarator qualifier. The fragment takes no
return type, default argument, exception specification or trailing return
type. It uses C++ tokens without macro expansion.

For the terminal name, the query performs the redeclaration lookup of
[dcl.meaning]/1 in the nominated context and its inline namespace set.
It follows neither using-directives nor class bases for that name. A
using-declaration can resolve an intermediate qualifier, and a terminal
using-declaration is an error when no actual declaration matches.
`DesignatorOptions::include_hidden_friends` enables declarations otherwise
available only to ADL, and defaults to false.
Uninstantiated dependent friend patterns and implicitly declared special
members are excluded. Members of an uninstantiated class template
pattern and conversion function templates are outside this query.

A bare name may designate an overload set. A parameter clause matches
adjusted canonical parameter types, with top-level cv removed, and also
matches variadic status, explicit object parameters and member cv/ref
qualifiers. It identifies one declaration, with ambiguity reported as an
error. Results that are not
an overload set are ambiguous without a clause as well, including same
signatures in distinct inline namespaces. A bare template name can
designate its template declaration. A name with a parameter clause and
no template argument list selects a non-template function. To select an
existing function template specialization with a clause, use a terminal
template-id, such as `n::f<int>(int)` or `n::f<>(int)`. Without a clause,
the supplied arguments and template defaults must identify the
specialization. Class and variable template-ids can also designate
existing specializations. A specialization made only while answering
a query cannot appear in the result.

The query returns `DesignatorError` for malformed input, a qualifier
that cannot resolve, no matching declaration, a using-only result or
ambiguity. `ScratchSetup` means the unit did not end at rest, for
example after a fatal diagnostic, or the private parsing context could
not be constructed. The original TU's AST, source manager and diagnostics
are unchanged.
Lookup uses the finished unit's module visibility, including names
made visible through imports.
The front end retains the semantic side tables used by the PCH snapshot
path, including inherited defaults, module visibility, and template
instantiation state. `kiln_driver::with_designator_session(frontend, f)`
restores one private copy of those tables, the AST, the evaluator, and
the source manager. The closure can make multiple queries through
`DesignatorSession::lookup`. The one-shot function runs a single lookup
in such a session. A pending member-reference error from forming the
qualifier yields `InvalidQualifier`. Pending errors from the terminal
name or its parameters yield `InvalidDesignator` when lookup would
otherwise succeed or report `NotFound`. The query discards its scratch
state after a parse or semantic
error, when the semantic context has unfinished expression work, when the
fragment can declare a type or local name, or when lookup changes the
declaration tables or expands a template beyond forming its defaults. The
next query pays the full cost of restoring this translation unit's finished
state, including when the previous query diagnosed a miss. A fatal diagnostic
requires an independent restore for each remaining query. Other lookups reuse their
scratch state, and allocations can accumulate until the session ends.

#### 4.3.2 Unified namespace-qualified lookup core (WP-3994)
`kiln_ast::lookup` owns the **single** core implementation of
namespace-qualified lookup (`[namespace.qual]`), scope filtering, and
ambiguity classification, shared directly by `Sema::lookup_qualified_walk`
and read-only tooling queries on a finished `Ast`:

- **`LookupKind`** (`Ordinary`, `Tag`, `Nested`, `All`, `Type`, `Namespace`;
  aliased as `kiln_ast::exact_map::NsLookupKind`) and `is_tag_kind` /
  `is_type_kind` / `is_invalid_typedef_name` / `scope_for_hiding`.
- **`LookupEdgeProvider` trait:** yields a primary namespace's local ordinary
  entries (`local_ordinary`) and its namespace-scope using-directives
  (`using_directives`, `has_no_using_directives`). `Ast` implements
  `LookupEdgeProvider` directly against its `LookupTables`; counterfactual
  lookup views can supply overlaid edges over the exact same core walk.
- **Core walk and filtering:** `Ast::accept_lookup`, `Ast::filter_lookup`,
  and `Ast::walk_ns_qualified` implement `[namespace.qual]/2` by delegating
  the using-directive closure walk to `kiln_ast::ns_lookup::walk_closure`
  (`ClosureOrder::DepthFirst`, §4.3.1 — visiting each namespace at most once
  with list-to-hash-set promotion past 32 namespaces and stopping along any
  branch that yields an acceptable declaration), parameterized by an `accept`
  predicate, a `visible` hook (module visibility:
  `Sema::module_visible_redecl` during parsing; `Ast::module_visibility()` /
  `Ast::module_visible_redecl` on a finished `Ast`), an `on_arrive(n, via)`
  arrival hook invoked first in the closure visit callback before collecting
  local entries, and a using-directive hit provenance sink (`UdirHit` for
  `Sema`, no-op for plain lookup).
  `Sema::lookup_qualified_walk` delegates its namespace branch directly to
  `Ast::walk_ns_qualified`, retaining only the dependent-context check, class
  member lookup, and lookup-mark recording.
- **Unified ambiguity classification and read-only entry points (`kiln_ast::lookup`):**
  `Ast::tag_type`, `Ast::designated_type`, `Ast::is_ambiguous_ordinary_lookup`,
  `Ast::is_ambiguous_namespace_scope_lookup`, and `Ast::classify_ns_lookup`
  own the canonical type-identity, namespace-alias canonicalization
  (`resolve_alias`), overload-set, invalid declaration, unresolved-using, and
  per-`LookupKind` dispatch rules (including the `LookupKind::All` same-scope
  tag + non-tag rule); both `Sema::is_ambiguous_lookup` /
  `Sema::is_ambiguous_namespace_scope_lookup` and `Ast::lookup_ns_qualified`
  delegate to them (`kiln_ast::exact_map` contains no lookup-classification
  logic of its own and re-exports `NsLookupKind`, `NsLookupEntry`, and
  `NsLookupResult`).
  - `NsLookupEntry { decl: DeclId, found: DeclId }`: `decl` is the resolved
    latest declaration (with any `UsingShadow` stripped), `found` is the
    declaration lookup actually hit (`UsingShadow` when found through a
    using-declaration, else `decl`).
  - `NsLookupResult`: `NotFound`, `Found(Vec<NsLookupEntry>)` (single entity,
    valid overload set, equivalent type/namespace aliases designating one
    entity, or same-scope tag + non-tag pair under `All`), or
    `Ambiguous(Vec<NsLookupEntry>)`.
  - `Ast::lookup_ns_qualified`, `Ast::lookup_ns_qualified_with_edges`,
    `Ast::lookup_ns_qualified_name` (does not mutate the interner when `name`
    is absent), and `Ast::lookup_ns_path` (resolves `NamespaceAlias` chains
    and equivalent namespace/alias sets along each path segment). Respects
    C++20 module visibility (`Ast::module_visibility()`).

#### 4.3.3 Exact-path `DeclMap` and pre-image lookup annotation (WP-3994)
When a tooling client applies a text edit for real and re-parses the edited
program `P'` (spec/driver.md "Exact-path edited re-run"), `DeclMap`
(`crates/kiln_ast/src/exact_map.rs`, `crates/kiln_ast/src/exact_map_equiv.rs`)
maps every declaration in `P`'s `Ast` to `P'`'s `Ast` via a **propose-then-certify**
architecture enforcing **Invariant I**:

- **Totality and 1-to-1 bijection:** every `DeclId` in `P` (`p_ast.decls.ids()`,
  including `p_ast.tu -> pp_ast.tu`) appears in **either** `forward`
  (`P DeclId -> P' DeclId`) **or** `unmapped` (`P DeclId -> UnmappedReason`),
  never both and never neither. `inverse` (`P' DeclId -> P DeclId`) is the
  exact inverse of `forward`. Whenever two `P` declarations compete for the
  same `P'` declaration—within one proposer or across proposers—or multiple
  `P'` declarations match one `P` declaration, none is guessed: every
  competing `P` declaration is evicted and marked `UnmappedReason::Ambiguous`.
- **Invariant I (certified on EVERY mapped pair `(d, d') ∈ forward`):**
  Every mapped pair `(d, d')` — whether kept, moved, interior, or implicit —
  simultaneously satisfies:
  1. **I-anchor:** `d` and `d'` have the same `DeclKind`, portable name, and
     (for source-anchored declarations) valid corresponding physical anchor:
     same `(file, shifted_extent)` and byte-equal source text for kept
     declarations, the explicit `MovedDecl` target span for moved declarations,
     or rigid shifted offset inside a mapped enclosing `MovedDecl` for moved
     interiors; for Pass 2 implicit declarations, unique structural role
     (special member kind, lambda ordinal, parameter index, `UsingShadow`
     target, or unique TU-scope builtin).
  2. **I-owner:** for every non-TU, non-explicitly-moved declaration,
     `owner_P'(d') == forward(owner_P(d))` across all AST ownership edges
     (template -> pattern/tparams, partial-spec/TTP -> tparams, function ->
     params, using -> shadows, closure -> owner, binding -> decomp, implicit
     guide -> class template, and `ctx`/lexical parent, walking transparently
     through `LinkageSpec` per `[dcl.link]/2` and `Ast::redecl_context`), and
     template/pattern pairs are mutually coherent.
  3. **I-sig (Tier-1 declared interface, strictly deny-by-default and strictly
     monotone):** `d` and `d'` have identical canonical declared interface under
     the final `forward` relation across exhaustive matches with zero wildcard
     arms on `DeclKind`, `TypeView`, `ExprKind`, `ArgView`, `TemplateName`,
     `Nns`, `ExcSpec`, `Scalar`, and `ConstValue`: effective `extern "C"`
     language linkage (`Ast::in_extern_c_context`), canonical types and
     qualifiers, function specifiers (`static`, `inline`, `virtual`, pure,
     `deleted`, `defaulted`, `constexpr`/`consteval`, `explicit`, exception
     specification, `abi_tag`, trailing `requires`), variable specifiers
     (`static`, `thread_local`, `constexpr`, `constinit`, `inline`, `abi_tag`),
     enum fixed underlying types and scoped bit, field types/bit-width/mutable/
     unnamed bits, template parameter lists (depths, indices, packs, NTTP
     types, nested TTP parameter lists, constraints, template-head `requires`),
     concepts, partial and explicit specialization primary templates and
     canonical arguments, `Using` target-set bijections and qualifiers,
     `UsingDirective` / `NamespaceAlias` / `UsingEnum` targets, `Friend`
     targets, `CXXDeductionGuide` and `CXXConversion` targets, constant values
     (including pointer member/union paths), and dependent signature
     expressions (`sizeof`, `alignof`, `decltype`, `noexcept`,
     `CXXPseudoDestructorExpr`, `UnresolvedLookupExpr` candidate-set
     bijections, etc.). Referenced entities use a strictly existential
     correspondence check (some mapped redeclaration in `e`'s group maps into
     `e'`'s group, or unmapped implicit/undeclared template specialization /
     target-fixed compiler-predeclared ABI record such as `std::__va_list` on
     aarch64), keeping `I-sig` strictly monotone in `R` and leaving entity
     splits/merges exclusively to the stratified `I-entity` outer pass.
     Recursion past the depth cap is denied as `ReferentUnmapped`.
  4. **I-entity (redeclaration-group coherence):** for every `P` redeclaration
     group `G`, all mapped members of `G` land in a single `P'` redeclaration
     group `G'`; and for every `P'` redeclaration group `G'`, all mapped
     pre-images of `G'` come from a single `P` redeclaration group `G` (no
     entity splits and no entity merges).
  `DeclMap::verify_invariants` verifies totality, bounds, bijection, I-anchor
  (kind/name/role), I-owner, I-sig, and I-entity on every mapped pair;
  `DeclMap::verify_invariants_with_sources` additionally verifies source-level
  kept-extent byte equality and edit/move anchor consistency.
- **Contract of `MAPPED(d)` (identity AND value, A1) vs Tier-3 content:**
  For every declaration `d` in `P` that `DeclMap` maps to `d'` in `P'`
  (`DeclMap::get(d) == Some(d')`), `MAPPED(d)` certifies **both** halves
  explicitly:
  1. **Identity:** place, semantic owner, declared interface, redeclaration-group
     coherence, and Itanium lambda closure numbering match (`I-anchor`,
     `I-owner`, `I-sig`, stratified `I-entity`), so every declaration/lookup
     row of `d` in `P` finds the corresponding declaration in `P'`.
  2. **Value:** every semantic answer computed for `d` during parsing and
     semantic analysis—constant-expression evaluations (`R-value`), layout and
     type-trait queries (`R-layout`), and concept/constraint satisfaction checks
     (`R-sat`)—is equal between `P` and `P'`; every stored constant initializer
     of a `Var` and stored value of an `EnumConstant` (plus complete `Enum`
     underlying integer type) is equal; and every complete class definition's
     storage layout is structurally stable (`R-record`).

  Definition content that does not compute a semantic answer under
  `-fsyntax-only` (e.g., runtime-only expressions inside non-`constexpr`
  function bodies, unevaluated default arguments, and non-`constexpr`
  namespace-scope variable initializers) is covered by written-reference
  projection (`Ast::written_refs` projected through `DeclMap::pre_image`) and
  is explicitly outside the value-equality promise (see named non-promise A3
  below).
- **Closed `UnmappedReason` enum (no `Other` catch-all):**
  - `NoExtent`: no §19 extent row recorded in `P` (non-implicit).
  - `MacroExpansion`: §19 full bounds, declared name, or namespace header
    tokens come from a macro expansion, or a contributing macro invocation
    spans files (a declaration written directly in a file that merely uses a
    macro inside its initializer or body still maps).
  - `Synthesized`: compiler-synthesized or implicit declaration that could not
    be matched through a mapped owner or unique builtin name (implicit
    special member, deduction guide, or lambda closure whose owner did not
    map, template instantiation, `TemplateParamObject`,
    `LifetimeExtendedTemporary`, implicit `UsingShadow` whose owner or
    target did not map, or `define_aggregate`-injected declaration).
  - `NonContiguousExtent`: §19 extent could not be resolved to a single
    contiguous file byte range (`SpansFiles`, `Synthetic`, `Imported`, or
    `StaleFile`).
  - `ExtentChangedByEdit`: a text replacement overlapped or modified the
    declaration's extent, kept source bytes differed between `P` and `P'`, or
    a moved compound declaration changed byte length so an interior
    declaration could not be shifted rigidly.
  - `DeletedByEdit`: a text replacement with empty or whitespace-only
    replacement text covered the declaration's entire extent and the
    declaration was not listed as moved.
  - `NoCounterpart`: expected `(file, byte_range, kind, name)` in `P'`
    matched no declaration in `P'`.
  - `Ambiguous`: multiple `P'` candidates matched or multiple `P`
    declarations competed for the same `P'` declaration.
  - `OwnerUnmapped`: `I-owner` failed — the declaration's semantic owner in
    `P` did not map to its candidate's semantic owner in `P'` (including
    interior declarations of a rejected/unmapped moved block, or declarations
    evicted during certification because their owner was evicted).
  - `SignatureChanged`: place was certified, but `I-sig` or `I-entity` failed
    — the declared interface differs between `P` and `P'` (e.g., a kept or
    moved declaration rebound a referenced type/value/concept/overload, an
    overload collapsed, a `using` target set changed, or a redeclaration
    group split/merged). For tooling clients, `SignatureChanged` is a finding.
  - `ReferentUnmapped { referent: UnmappedReferent, read: ReferentReadKind }`:
    place was certified, but either `I-sig` depended on an unmapped referent
    (`Signature`), or `R-equal` / stored-value comparison / `R-record` detected
    a semantic-answer or class-layout mismatch (`ConstantValue`, `Layout`,
    `AccessOrSatisfaction`). `UnmappedReferent` is a closed 2-variant enum
    (`Decl(DeclId)` | `Unattributed`); **`Unattributed` always means NOT
    mapped** (A2) and increments `DeclMap::unattributed_referent_count()`.
    Kept strictly separate from `SignatureChanged` because for tooling clients
    `ReferentUnmapped` is a refusal rather than a finding.
- **Two-phase propose-then-certify algorithm:**
  1. **Phase 1 — Proposers (candidate relation `C`, zero equivalence calls):**
     Purely structural proposers build a 1-to-1 candidate bijection `C` (with
     `Ambiguous` on any collision on either side) using sorted `(file, start,
     end)` extent tables merged in O(N log N) and moved blocks stored in a
     sorted interval index looked up in O(log K):
     - *Pass 0:* `p_ast.tu -> pp_ast.tu`.
     - *Pass 1A (kept declarations + unique TU-scope builtins):* unedited and
       edited files match by physical file identity (`(dev, ino)` on Unix,
       normalized path elsewhere), shifted §19 byte range, byte-equal kept
       source text (for non-open scopes), `DeclKind`, portable name, and
       inclusion ordinal. Braced `Namespace`, `LinkageSpec`, and `Export`
       scopes whose header and closing `}` are untouched shift their closing
       offset across interior edits.
     - *Pass 1B & 1C (explicit `MovedDecl`s and rigid moved interiors):* match
       by `(target_file, target_start, target_end, DeclKind, portable_name)`
       in `P'` (and rigid shifted offsets inside length-preserving moved
       blocks), with zero signature comparisons during proposal.
     - *Pass 2 (owner-mapped implicits):* structural role proposals for
       implicit class special members, `UsingShadow` / `ConstructorUsingShadow`,
       implicit deduction guides, lambda closures and their members, implicit
       `ParmVar`s and template parameters, and unique TU-scope builtins.
  2. **Phase 2 — Single Certifier (`R := C` monotone greatest fixed point):**
     Stores `R` and its inverse in dense `u32` vectors indexed by `DeclId`
     with a fresh epoch-reset dense `TypeMemo` per sweep:
     - *Inner loop:* sweeps `R` checking `I-owner`, template/pattern coherence,
       `I-sig`, `R-equal` (recorded `R-value`, `R-layout`, `R-sat` semantic
       answers), stored-value equality (`Var` constant init, `EnumConstant`
       value, complete `Enum` underlying integer type), and `R-record`
       (structural class layout stability), deleting any failing pair
       immediately and repeating until a full sweep deletes nothing. Because
       every inner-loop predicate is monotone in `R`, the inner loop converges
       to the unique greatest local fixed point regardless of sweep order.
     - *Outer loop (stratified `I-entity`):* at each local fixed point,
       checks redeclaration-group coherence across all mapped groups; poisons
       (deletes) EVERY pair of EVERY splitting or merging group and repeats
       the inner loop until a full inner+outer pass deletes nothing.
     - *Reason classification (Stage D):* every pair in `C \ R` is classified
       deterministically against the FINAL certified `R` (`OwnerUnmapped` when
       `I-owner` failed, `Ambiguous` when poisoned by `I-entity`,
       `SignatureChanged` when `I-sig` differs, and
       `ReferentUnmapped { referent: UnmappedReferent, read: ReferentReadKind }`
       when `I-sig` depends on an uncorresponded referent / unmapped template
       pattern / depth cap or when `R-equal`, stored-value comparison, or
       `R-record` detects a semantic-answer or class-layout mismatch),
       guaranteeing byte-identical `forward` AND `unmapped` regardless of
       proposer order or sweep order.
- **Paste-floor validation (WP-4032 condition (d)):**
  `validate_paste_floor_in_p` and `validate_paste_floor_in_p_prime` certify an
  optional namespace-scope floor declaration `F` in `P` against `ExactPathEdit`
  and the real `P'`: no edit in `F`'s file may touch, replace, or modify `F`'s
  §19 extent (including an insertion at `F`'s first byte `floor_start`), no
  non-whitespace/non-comment pasted token, no moved declaration target, and no
  genuinely new namespace opening in `P'` (absent from `P` at the corresponding
  unedited/shifted expansion location — existing unmapped header namespaces such
  as macro-made `_GLIBCXX_BEGIN_NAMESPACE_CXX11` are not treated as new) may
  land at or before `F`'s first token in TU translation order (including across
  `#include` boundaries via `SourceManager::include_loc`). In `P'`, `F` MUST
  exist intact at its exact shifted extent with matching kind and name (never
  falling back to a raw shifted byte offset); if `F` was removed, replaced, or
  cannot be uniquely located intact in `P'`, validation fails closed. Violations
  return a closed `FloorViolation` enum (`InvalidFloor`,
  `PastedTokenBeforeFloor`, `MovedDeclBeforeFloor`, `NewNamespaceBeforeFloor`,
  `FloorUnlocated`, `FloorModified`).
- **Annotated lookup on `P'`:** `DeclMap::lookup_ns_qualified`,
  `DeclMap::lookup_ns_qualified_name`, and `DeclMap::annotate_lookup` return
  `MappedNsLookupResult` (`NotFound` / `Found(Vec<MappedNsLookupEntry>)` /
  `Ambiguous(Vec<MappedNsLookupEntry>)`) where each `MappedNsLookupEntry`
  carries `decl` (`P'` `DeclId`), `found` (`P'` `DeclId`),
  `pre_image: Option<DeclId>` (`DeclMap::pre_image(decl)`), and
  `found_pre_image: Option<DeclId>` (`DeclMap::pre_image(found)`).
- **Determinism:** every map and index uses deterministic `DeclId` order;
  `DeclMap::to_canonical_string` produces byte-identical output across
  sequential, multi-threaded, reverse-sweep, and permuted-proposer runs.
- **Position-dependent inputs (`T` / `N` / `A` / `C` / `K`), rules, and
  closed refusal/note contracts:**
  A declaration's semantics at its position in a translation unit depend on
  five inputs:
  1. **`T` (Tokens):** preprocessed token stream produced for the declaration
     and kept text (macro bindings, builtin macros, directives, `_Pragma`).
  2. **`N` (Names & entities):** lexical/qualified/ADL lookup and redeclaration
     groups (covered by `DeclMap`'s Invariant I certification and written
     references).
  3. **`A` (Ambient state & lexical context):** every `Sema` state field in the
     `ambient` census (`Sema::ambient`, `spec/sema.md` §8b), system-header
     region status, active `#pragma clang/GCC diagnostic` severity mappings,
     and the enclosing lexical block chain + TU module region.
  4. **`C` (Source coordinates):** line, column, file name, base file, and
     include depth decoded by preprocessor builtins or semantic builtins.
  5. **`K` (Configuration & inputs):** TU command line, target, options,
     lookups, loaded files/resources/BMIs, and clock (enforced by D1–D6 in
     `spec/driver.md`).

  Driver-level exact-path re-run (`spec/driver.md`) enforces these inputs
  structurally rather than by ad-hoc pragma lists:

  - **Rules A-sample, A-equal, A-inert (`Ambient` funnel, `crates/kiln_sema/src/ambient.rs`):**
    - *Funnel & epoch:* every ambient `Sema` field (`pack`, `ms_struct_pragma`,
      `fp_pragma`, `vis_stack`, `pragma_attrs` with macro-expanded token
      digests, `clang_sections`, `optimize_off`, `weak_pending`,
      `extname_pending`, `reverted_traits`, `glibc_float128_alias`,
      `module_ambient`) lives
      privately behind `Ambient`; every mutation passes through
      `Sema::ambient_mut()` and bumps `Ambient::epoch`. A debug assertion
      verifies that `INERT` pragma events never move the ambient epoch.
    - *Rule A-sample:* when §19 declaration extents are enabled, the parser
      samples `Ambient::epoch` at every declaration entry (including every
      late-parsed class member body, default argument, NSDMI, exception
      specification, contract specifier, and attribute-argument part) and exit,
      capturing a portable `AmbientSnapshot` (exhaustive destructure of
      `AmbientState`, zero wildcard arm) whenever the epoch changed.
    - *Rule A-equal:* for every `MovedDecl` (and matched nested declarations),
      entry snapshots across all parts in `P` and `P'`—plus
      `SourceManager::is_in_system_header`—must be equal; any mismatch refuses
      with `InvalidMoveReason::AmbientStateMismatch { field: AmbientField }`.
    - *Rule A-inert:* if any moved declaration or edited span itself mutates
      ambient state (e.g., a `typedef __float128 _Float128;` setting
      `glibc_float128_alias`, or a late-parsed pragma leaking out of a class
      body), `run_exact_path` refuses with
      `InvalidMoveReason::MovedDeclChangesAmbientState { field: AmbientField }`.
    - *`ORDERED` pragmas:* `#pragma weak`, `#pragma redefine_extname`, and
      `#pragma unused(...)` whenever any target does not resolve to a parameter
      or non-`extern` function-local declaration (including all namespace-scope
      pragmas and in-function / inline-member-body / lambda-initializer pragmas
      referencing namespace-scope, block-scope `extern`, or undeclared names)
      are recorded in TU translation order; in-function `#pragma unused(...)`
      whose targets all resolve to parameters or non-`extern` function-local
      declarations are not recorded so they do not refuse unrelated
      namespace-scope moves. Crossing an `ORDERED` pragma, containing one
      inside a moved declaration, or naming a declared identifier of a moved
      declaration refuses with
      `InvalidMoveReason::OrderedPragmaConflict { pragma, targets }`.
  - **Rule A-chain (enclosing lexical context + module region):**
    For every `MovedDecl`, Kiln walks outwards through `ast.decls.lexical_ctx`
    matching exhaustively on `DeclKind` (zero wildcard arm). Plain named
    namespaces with no attributes and no `inline` are erased (so moves across
    plain namespace blocks of any nesting depth stay `Ok`), while `inline`
    namespaces, unnamed namespaces, attributed namespaces (`visibility`,
    `type_visibility`, `abi_tag`, `deprecated`, `unavailable`, ...),
    `LinkageSpec` (`extern "C"` / `extern "C++"`), `Export`, non-namespace
    scopes, and the TU `ModuleRegion` (none, global module fragment, purview of
    module `M` + partition, private fragment) are preserved. Any mismatch
    refuses with
    `InvalidMoveReason::LexicalContextMismatch { component: LexicalContextComponent }`.
  - **Rule S-state (`#pragma clang/GCC diagnostic`):**
    The active pragma-set diagnostic mapping is ambient state. For every
    `MovedDecl`, `DiagEngine::pragma_state_digest_at` at source in `P` and
    destination in `P'` must be equal; any difference refuses with
    `InvalidMoveReason::DiagnosticStateMismatch` (regions with identical
    mappings stay `Ok`).
  - **Rule T (macro environment & `T-oracle`):**
    All `#define`, `#undef`, `#pragma push_macro`/`pop_macro`, `-D`/`-U`,
    built-in macros, and header-unit macro events are recorded when
    `record_directives` is on. Every identifier written in a `MovedDecl` (lexed
    with `kiln_lex`, skipping comments/string/char literals, including
    function-like macro names without `(`) or mentioned/expanded directly or
    transitively from its source or target span must have the same active
    `MacroBindingState` at source in `P` vs target in `P'`, else
    `InvalidMoveReason::MacroBindingMismatch(Box<MacroBindingMismatch { ident, source, target }>)`.
    In tests, **T-oracle** compares the full preprocessed `TokenTable` streams
    of `P` and `P'` on moved and kept ranges with coordinate builtins replaced
    by placeholders.
  - **Rule C (Coordinates: `C-pp`, `C-sema`, `C-lint`, changed-only notes,
    `KeptLineShift`, and `coordinate_read_count`):**
    - *Rule C-pp:* `kiln_pp::Builtin::position_class()` exhaustively classifies
      every builtin macro (zero wildcard arm) into `Constant`,
      `Coordinate(Line | File | FileName | BaseFile | IncludeLevel)`, or
      `Stateful(Counter | Timestamp | Date | Time)`. The central dispatcher in
      `expand.rs` records every non-`Constant` builtin use with its 64-bit
      expanded-spelling digest.
    - *Rule C-sema:* every semantic coordinate read (`__builtin_LINE()`,
      `__builtin_COLUMN()`, `__builtin_FILE()`, `__builtin_FILE_NAME()`,
      `std::source_location::current()`, contract violation sites,
      `std::meta::source_location_of`, `[[clang::annotate]]`, and semantic
      function-name printers—`__PRETTY_FUNCTION__` and
      `source_location::function_name()`—when formatting an unnamed tag or
      lambda as `(unnamed ... at F:L:C)` / `(lambda at F:L:C)` via
      `AstNames::pos_observer`) flows through `Sema::pos_read_presumed` /
      `Sema::note_pos_read`, recording an 8-byte `PosRead { loc, channel }`
      when extents are enabled.
    - *Rule C-lint:* `crates/kiln_ast/clippy.toml`,
      `crates/kiln_sema/clippy.toml`, `crates/kiln_oven/clippy.toml`, and
      `crates/kiln_codegen/clippy.toml` disallow direct calls to
      `SourceManager::{presumed_line_col, line_col, presumed_file_name,
      file_name, include_loc}`; diagnostic/dump/metadata-only sites carry
      `#[expect(clippy::disallowed_methods, reason = "position: ...")]`
      pinned in `xtask/position-disallowed-expects.txt` and verified by
      `xtask::position_lint`.
    - *Channel outcomes (only values that actually change between `P` and `P'`
      produce a note, shift, or refusal; `ExactPathUnit::coordinate_read_count`
      and `ExactPathReport::coordinate_read_count` expose the plain audit count
      of all coordinate reads observed in `P`):*

      | channel | source forms | outcome when the value differs |
      |---|---|---|
      | line | `__LINE__`, `__builtin_LINE()`, `source_location::line`, contract site, `std::meta::source_location_of`, `[[clang::annotate]]`, `__PRETTY_FUNCTION__` / `source_location::function_name()` naming an unnamed tag/lambda | moved decl: `MovedLineFileNote { kind: Line }`; kept decl: per-file `KeptLineShift` |
      | column | `__builtin_COLUMN()`, `source_location::column`, contract site, `std::meta::source_location_of`, `__PRETTY_FUNCTION__` / `source_location::function_name()` naming an unnamed tag/lambda | moved decl: `MovedLineFileNote { kind: Column }`; kept decl: per-file `KeptLineShift` |
      | file | `__FILE__`, `__FILE_NAME__`, `__builtin_FILE()`, `__builtin_FILE_NAME()`, `source_location::file_name`, contract site, `std::meta::source_location_of`, `[[clang::annotate]]`, `__PRETTY_FUNCTION__` / `source_location::function_name()` naming an unnamed tag/lambda | moved decl: `MovedLineFileNote { kind: File }`; kept decl: per-file `KeptLineShift` |
      | base file | `__BASE_FILE__` | moved decl: `MovedLineFileNote { kind: BaseFile }` if ever different (same main file stays unchanged) |
      | include depth | `__INCLUDE_LEVEL__` | **refusal** `InvalidMoveReason::BuiltinValueChanged { builtin: PositionBuiltin::IncludeLevel }` (same-depth stays `Ok`) |
      | counter | `__COUNTER__` | **refusal** `InvalidMoveReason::CounterConflict` (`InMovedSpan` for moved text; `CrossedKeptUse` when crossed by a move or when count/order changes in an in-place edit) |
      | file time | `__TIMESTAMP__` | **refusal** `ExactPathError::InputDrift` (D5) |
      | date, time | `__DATE__`, `__TIME__` | pinned by `ExactPathConfig` clock injection (D5) |
      | any of the above in declared interface | array bound, template argument, `noexcept` operand | `UnmappedReason::SignatureChanged` from `DeclMap` certifier, plus the channel note/shift above |

      Plain function-name values (`__func__`, `__FUNCTION__`,
      `__builtin_FUNCTION()`) do not read source coordinates and emit no
      coordinate note; `__PRETTY_FUNCTION__` and
      `source_location::function_name()` emit no coordinate note unless they
      format an unnamed tag or lambda as `(unnamed ... at F:L:C)` /
      `(lambda at F:L:C)`, in which case `AstNames::pos_observer` records the
      tag's presumed `(file, line, col)` read through Rule C-sema so moved
      tags produce `MovedLineFileNote` and shifted kept tags produce
      `KeptLineShift`.
      For kept declarations whose coordinates actually changed, `ExactPathUnit`
      and `ExactPathReport` report one per-file aggregate
      `KeptLineShift { file, uses, declarations, sample_locations }` (with up
      to 5 sample `(line, col)` locations in `P`).
  - **In-place-edit property:**
    An in-place rename of a namespace opening (`moves` empty) whose body
    contains `__COUNTER__`, `__LINE__`, `__INCLUDE_LEVEL__`, or
    `#pragma clang diagnostic` succeeds (`Ok`) with zero refusals (and zero
    notes/shifts when lines and columns of reads do not change); a respelled
    qualifier that shifts only columns on its line produces at most a `Column`
    note (or `KeptLineShift` for kept column reads) and never a `Line` or
    `File` note.
  - **Symmetric error-diagnostic multiset gate:** `run_exact_path` refuses with
    `InvalidMoveReason::DiagnosticErrorMismatch` whenever `P'`'s error
    diagnostic count or `(Option<DiagId>, String)` multiset differs from `P`'s
    in either direction.
  - **Unmapped reasons (`UnmappedReason`) and result-equality certification
    (`R-value`, `R-layout`, `R-sat`, `R-record`, `R-equal`, WP-3994 r7):**
    For every kept declaration `d`, `MAPPED(d)` certifies **both** identity and
    value (A1 above): every declaration row of `d` that found an entity in `P`
    finds the corresponding entity in `P'`, AND every semantic answer computed
    for `d` is equal between `P` and `P'`. Rather than tracking reads across
    internal evaluator paths, Kiln records and compares the **answers** at the
    three semantic engine boundaries (all non-snapshotted scratch gated on
    `decl_extents` inside `Ambient`'s `AnswerTracker`):
    1. **`R-value` (`Sema::with_oven<R: EvalAnswer>`):** `Sema::with_oven` is
       the single private door to `Oven` (`crates/kiln_sema/src/oven_bridge.rs`).
       Its closure return type carries the trait bound `R: EvalAnswer`, where
       `EvalAnswer` is sealed by a private supertrait (`sealed::Sealed`) inside
       `crates/kiln_sema` (enforced against the real `libkiln_sema.rlib` by
       `crates/kiln_sema/tests/eval_answer_compile_fail.rs`), so neither an
       unsealed return type nor an external `impl EvalAnswer` can compile. On
       exit (and on `carried_lookup` / `early_immediate_value` fast paths),
       numeric/bool/tag answers fold into the active reader frame's 128-bit
       `val_digest` and `ConstValueId` answers append to `val_ids` (compared in
       `R-equal` via `same_const_value`).
       *Invariant for `()` and stub answers (`PreparedStub`, `FrameObject`):*
       these record **only that a call happened** (a fixed tag byte, never an
       opaque compilation index or frame slot); every `with_oven` call
       returning one of these MUST either be purely diagnostic/side-effect-free
       with respect to declaration semantics (caught by the symmetric error
       gate on error) or have its semantic outcome returned and recorded by a
       subsequent `with_oven` / `EvalAnswer` call.
       *Reflection values (`Scalar::Reflection`):* `same_const_value` projects
       C++26 `std::meta::info` values across `P` and `P'` under `R` (`Null`,
       `Type` preserving top-level alias/typedef identity per `[expr.reflect]/6`,
       `Decl`/`Namespace`/`NamespaceAlias`, `Template`, `Value`/`Object`,
       `BaseSpec`, `FnParam`, declaration-attached `Annotation`, and populated
       `DataMemberSpec`), failing closed (`ReferentUnmapped`) only for
       unpopulated Oven-only `DataMemberSpec` handles (not mirrored into
       `ReflectionTable::dms` under `-fsyntax-only`) and base-specifier or
       unattached `Annotation` handles.
    2. **`R-layout` (`SealedLayoutCache` + trait evaluator + `layout_lint`):**
       `Sema`'s `layout_cache` is sealed in `crates/kiln_sema/src/layout.rs`
       behind one private wrapper (`SealedLayoutCache`, transparent `Snap` impl
       preserving PCH `FORMAT_VERSION == 239` / `SCHEMA_HASH ==
       0060e9f347ca4bbe`). Every layout query—**hit or miss**—folds `(size,
       align, field/base offsets)` into the current reader's 128-bit
       `layout_digest`. `xtask/src/layout_lint.rs` enforces that zero files in
       `crates/kiln_sema/src/` outside `crates/kiln_sema/src/layout.rs` call
       `target::size_align`, `kiln_abi::{ensure_layout, type_size_align,
       record_layout, array_layout, Layouter}`, `kiln_abi::layout::*`, or
       `.layouts.get`. The type-trait evaluator (`eval_type_trait`,
       `StructuredBindingSize`, `build_array_type_trait`,
       `build_expression_trait`) and `__builtin_offsetof` funnel their
       boolean/numeric answers into the same `layout_digest`.
    3. **`R-sat` (`SealedSatCache`):** `ConceptState::sat_cache` is sealed in
       `crates/kiln_sema/src/templ/concepts/sat_cache.rs` behind one private
       accessor (`query_sat_cached`, transparent `Snap` impl). Every
       satisfaction query—**hit or miss**—and every non-dependent `RequiresExpr`
       folds its `(ok, hard_err)` result into the current reader's 128-bit
       `sat_digest`.
    4. **Strict reader frames & `SubEngine` isolation:** declaration scopes
       (always popped on every exit path, including empty `decls`), late-parsed
       class member parts, and template-instantiation frames attribute answers
       to the owning declaration or specialization. Nested engine executions
       (`with_oven`, `query_sat_cached` miss, trait evaluation) run inside
       `ReaderFrame::SubEngine` so cache hits and cache misses produce
       identical digests on the outer reader. Recording an answer with no
       active reader frame triggers a `debug_assert!` failure (never a silent
       drop).
    5. **`R-equal`, stored-value comparison, and `R-record`:** inside
       `DeclMap::build_with_answers`'s monotone certifier inner loop (joint with
       `I-owner`, `I-sig` including Itanium closure `mangling.number` +
       `mangling.context`, and stratified `I-entity`):
       - `R-equal` compares `sat_digest` (`AccessOrSatisfaction`),
         `layout_digest` (`Layout`), and `val_digest` + element-wise `val_ids`
         via `same_const_value` (`ConstantValue`).
       - Stored-value comparison directly compares every kept `Var`'s evaluated
         constant initializer (`VarEvalState::Value`), every `EnumConstant`'s
         value, and every complete `Enum`'s `int_type` (`ConstantValue`).
       - `R-record` computes the greatest fixed point over complete class
         definitions: a complete record `r` is layout-stable iff it is
         forward-mapped, its base and field lists correspond 1-to-1 in order
         with matching virtuality, bit-field widths, layout attributes (both
         `ALIGNED` / `cold.alignment` across `self_and_prev` and boolean layout
         flags across redeclarations), `record_pack`, `is_ms_struct`, and
         layout-affecting `DefinitionBits`, and every type occupying storage in
         it is stable. At every structural level (before canonicalizing
         `ConstantArray`, `QualifiedArray`, `IncompleteArray`, `Complex`,
         `Atomic`, or `Vector` elements), `R-record` walks the layout sugar
         chain (`Ast::layout_desugar_once`, matching
         `kiln_abi::Layouter::type_info`) and structurally compares layout
         attributes on every typedef/alias along the chain (without requiring
         intermediate typedef `DeclId`s to be mapped), as well as `Enum`
         underlying types and alignment attributes; it never peels pointers or
         references into pointee storage (while still checking outer aligned
         typedefs wrapping them). Synthesized record definitions and fields
         (implicit specializations, nested synthesized member classes such as
         `_Vector_impl`, and synthesized bodies of `extern template`
         specializations) are verified recursively without false no-op
         evictions. Unstable records are evicted with `ReferentReadKind::Layout`.
    - **Closed `UnmappedReason::ReferentUnmapped` & `UnmappedReferent` (A2, Item 5):**
      `UnmappedReason::ReferentUnmapped { referent: UnmappedReferent, read: ReferentReadKind }`
      uses two closed enums:
      - `ReferentReadKind`: `Signature`, `ConstantValue`, `Layout`,
        `AccessOrSatisfaction`. **`ReferentReadKind::OverloadOutcome` is
        removed** (Item 5): a changed runtime overload selection inside a kept
        declaration body is reported directly by written-reference projection
        comparing `P`'s `Ast::written_refs` (`WrittenRef::entity`) against
        `DeclMap::pre_image(pp_wr.entity)` on `P'`'s `Ast::written_refs`
        (normalized via `Ast::first`), yielding the tooling client's Stage-H
        `Changed` projection verdict (or unmapped-target refusal when
        `pre_image` is `None`); overload flips that affect a constant value,
        type, or signature are additionally caught by `R-equal` or `I-sig`.
      - `UnmappedReferent`: `Decl(DeclId)` | `Unattributed`. **`Unattributed`
        always means NOT mapped** (A2), and `DeclMap::unattributed_referent_count()`
        (surfaced on `ExactPathUnit` and `ExactPathReport`) tracks the per-unit
        census of `Unattributed` evictions.
      - **Deterministic §4 attribution order (never decides `MAPPED`):** in
        Stage D against the final certified `R`, `ReferentUnmapped` selects
        `referent` in order: (1) a stored-value-changed variable or enumerator
        named by `d`'s AST definition; (2) an `R-record` blame, entry-level
        attribution hint, or direct AST mention pointing to an unmapped
        declaration; (3) `UnmappedReferent::Unattributed`.
    - **Pointer-mention rule (§7):** a pointer or reference to an unmapped class
      is `ReferentUnmapped(Signature)` unless a mapped redeclaration of the
      class exists (e.g., an untouched leading `struct S;` forward declaration
      in `S`'s redeclaration group keeps `S*`/`S&` `MAPPED`; without one,
      `constexpr S* kp = nullptr;`, `S* p = nullptr;`, and `void f(S&);` yield
      `ReferentUnmapped { read: Signature, .. }`).
    - **Explicit §6 scope & named non-promise (A3):**
      1. *Declaration-level granularity:* answers are aggregated per declaration
         (plus late-parsed parts and template specializations).
      2. *Digest + exact value comparison:* scalar/layout/satisfaction answers
         use 128-bit running digests; `ConstValueId` answers are compared
         structurally via `same_const_value`.
      3. *Speculative folds:* trial/warning folds run inside `SubEngine`
         isolation; deterministic order-independent re-evaluation keeps digests
         identical when results are unchanged.
      4. *Coarse `R-record` class refusal:* a complete class holding an unstable
         by-value member or base class is conservatively evicted as
         `ReferentUnmapped(Layout)` even if its outer `(size, align)` happens to
         coincide.
      5. *Identity relation for edited declarations:* an edited class definition
         has no mapped redeclaration unless a separate untouched redeclaration
         exists (tracked as follow-up gap row `WP-4151` in `docs/BACKLOG.md`).
      6. *Pointer/reference mentions:* require a mapped redeclaration of the
         pointed-to class per the pointer-mention rule above.
      7. **Named non-promise — results never computed under `-fsyntax-only` (A3):**
         `DeclMap`'s value-equality guarantee covers only semantic results
         actually computed by the front end under `-fsyntax-only`. Results never
         computed under `-fsyntax-only`—specifically (a) object/stack layouts
         computed only by codegen inside non-`constexpr` function bodies (e.g.,
         `int f() { S s; return 0; }` when `sizeof(S)` is not queried) and (b)
         non-`constexpr` namespace-scope variable initializers (`int g = fn();`)
         whose constant evaluation is not attempted under `-fsyntax-only`—are
         **explicitly outside the `MAPPED(d)` value promise** (pinned by the
         `ExpectedOutsidePromise` A3 boundary cell in
         `crates/kiln_driver/tests/exact_path_matrix.rs::stage2_r7_a3_never_computed_boundary_cell`).
  - **PCH/BMI schema:** wrapping `Sema`'s ambient fields in `Ambient` bumped
    the PCH snapshot `FORMAT_VERSION` (`238 -> 239`, `SCHEMA_HASH ==
    0060e9f347ca4bbe`); BMI capsule and BMI image formats are unchanged.
    `SealedLayoutCache` and `SealedSatCache` use transparent `Snap` impls, and
    `Ambient`'s exact-path coordinate and `AnswerTracker` logs are
    non-snapshotted scratch.

##### Namespace paste positions (WP-4046)

`kiln_driver::placement_admissible(ast, sm, pp, file, offset)` checks a
decoded byte offset using the declaration extents (§19) and preprocessing
record of the finished unit. A structure-only record is sufficient.
`FrontEnd::placement_admissible(file, offset)` reads the same evidence
from the run and returns `NoRecord` when the run omitted the record.
The caller supplies a newline on each side of the paste, checks that the
opening is an opening of the destination, and checks any placement floor.

```rust
pub struct Placement { pub opening: DeclId, pub prev: Option<DeclId>, pub next: Option<DeclId> }
pub enum PlacementReason {
    NotInUnit, NotEditable, MultipleInstances, OutsideIncludeGuard, SkippedGroup,
    InsideMacroInvocation, InsideDirective, InsideComment, NotMemberBoundary,
    InsideLinkageOrExport, OpeningSpansFiles, UnknownText, NoRecord,
}
```

The position must satisfy each step in order.

1. The file was entered from source (`NotInUnit` for an absent file,
   `NotEditable` for precompiled inputs). Exactly one entered instance
   has live text at the offset. A position in no live instance gives
   `SkippedGroup`, and a position in several gives `MultipleInstances`.
   A paste at the `#` of a continuing or closing conditional directive
   (`#elif`, `#elifdef`, `#elifndef`, `#else`, `#endif`) lands at the end
   of the branch that directive closes and is checked for liveness and
   include-guard membership against that preceding branch (WP-4223).
2. If more than one inclusion directive resolved to the file, including
   skipped inclusions, the position lies in the file's recognized include
   guard group or a `#pragma once` took effect in that file. Otherwise
   it is `OutsideIncludeGuard`.
3. The position is outside the strict interior of the outermost macro
   invocation. Its start and end are available boundary positions.
4. The position belongs to the innermost namespace opening whose body
   contains it, including the positions just after its opening brace
   and just before its closing brace. A nested namespace definition
   selects its innermost component. A top-level include recursively
   shares the translation-unit opening. An opening whose braces span
   instances, or text entered from inside a namespace or declaration,
   gives `OpeningSpansFiles`. A linkage or export block and every
   namespace opening inside it give `InsideLinkageOrExport`, including
   when all of that namespace's openings share one wrapper. A later
   widening can admit positions with independently verified linkage
   and export context.
5. A position strictly inside the full extent of a lexical member of
   that opening gives `NotMemberBoundary`. Macro-made declarations
   use the invocation range, and the namespace's own header belongs
   to its parent opening.
6. Lex the gap from the preceding member's end to the next member's
   start, or to the opening's boundaries. A position in a comment, at a
   line comment's newline, or at EOF immediately after a line comment
   ending in a `\` (or trigraph `??/`) line-splice prefix gives
   `InsideComment`. A position strictly between a preprocessing
   directive's `#` and its logical end (`Eod`, after any `\` line
   continuations), between the `\r` and `\n` of its CRLF terminator, or
   at a directive's EOF end immediately after a `\` (or trigraph `??/`)
   line-splice prefix gives `InsideDirective` (WP-4223). A trailing
   line-splice prefix includes any trailing spaces, tabs, `\v`, or `\f`,
   optionally followed by a lone `\r`, after the `\` (or `??/` when
   trigraphs are enabled), matching the lexer's Phase-2 splice rule so a
   paste's leading `\n` cannot be spliced into a directive or `//` comment
   at EOF. Under the
   newline-on-each-side paste contract (`\n<paste>\n`), both the
   directive's `#` itself (`at == start`, keeping `#` intact on its own
   line after `<paste>`) and its logical end before the terminating
   newline or at EOF without a trailing line-splice prefix (`at == end`,
   unless refused as `InsideComment` by a trailing `//` comment; a
   trailing `/* ... */` block comment ends before `end`, so `at == end`
   is admissible) are admissible boundary positions. The gap may contain
   whitespace, comments, directives, empty declarations, skipped text and
   macro invocations that expand to nothing. Unaccounted live tokens,
   unknown text or invalid text boundaries give `UnknownText`. A gap that
   contains a module declaration without a recorded member extent also
   gives `UnknownText`. A missing or unusable preprocessing record,
   including a truncated record or an exhausted location space, gives
   `NoRecord`.

`opening` is the actual opening's declaration or the translation unit.
`prev` and `next` are the neighbouring lexical members, including members
read through a header at its inclusion directive in the queried file.
A template member is identified by its template declaration. Members
that share a macro invocation or declarator group retain their order.
The unit-level index builds lazily in O(n log n) for n namespace-scope
member extents; it also folds included members up the include stack once
per opening and entry. Each physical member row takes 12 bytes. Within
each opening and instance the rows are sorted by start. Lookup uses
binary searches over member, inclusion, scope and macro positions, an
include-stack walk, and raw lexing of the gap. The source manager tracks
macro output and invocations with no expansion entry to identify empty
invocations. This evidence and the index are transient.

See `crates/kiln_driver/tests/placement.rs` for boundary, comment,
directive, macro, guard, inclusion and inactive conditional cases. The
exact-path certification counterpart to the inactive-paste test awaits
WP-3994.

##### Namespace qualifier edits at a written site (WP-4047, WP-4068, WP-4069, WP-4309)

`kiln_driver::RequalSession::new(ast, sm, pp, cf)` uses the original
unit's written references, source, preprocessing record and a proposed
namespace view. `requal_admissible(&session, row, target, rooted)` checks
an insertion before an unqualified name, including the leading `::`
token boundary. It refuses declarator-id terminal rows as
`DeclarativeRow`. `respell_admissible(&session,
row, replaced, target, rooted)` replaces the first `replaced` named
components of a qualified name. Its domain includes declarative rows
such as using-declarators and explicit-specialization targets. Both take
a target namespace `NsRef` and return the named components to write,
with a leading `::` when `rooted` is true. A zero-component replacement
with the translation unit as target and `rooted == false` tests the
existing spelling. The terminal name and any components beyond
`replaced` are retained. The target path is the named namespace chain
from the translation unit, with aliases resolved.

For a qualified operator or literal-operator declarator-id, lookup uses
the recorded typed name and compares the full candidate set. The edit
retains every token of the operator-function-id. For a conversion
redeclaration, the query can replace only the namespace components before
the class. It proves that the retained class name still denotes the same
class and keeps its member lookup and conversion-type-id. A conversion
with an edited namespace view gives `ConversionTypeLookup` because the view may
change lookup inside the retained type-id (WP-4645).

For a kept out-of-line member definition whose enclosing class moves,
the class definition must be pasted before the member declarator, in a
namespace the declarator's lexical namespace encloses. Lookup at that
exact declarator must still find the same first class component. The
same proof applies when a class template or an enclosing class carries
the member. Only this owner's out-of-line declarations are treated as
separately editable. Ordinary namespace lookups still refuse a class
move that leaves an out-of-line declaration.

`respell_member_declarator_admissible` checks one requested form of an
out-of-line member declarator. Each result carries the namespace
components and the affected source locations, or a reason for refusing
the form. Unrooted qualification uses the ordinary replacement query
for any declarator shape. Its lookup starts in the declarator's lexical
context and can be shadowed by an enclosing namespace or a using-directive.
A parenthesized rooted declarator-id such as `R (::ns::X::f)(...)` or
`R (::ns::X::count) = 7` requires supported syntax and a safe macro
boundary. A rooted declarator-id and trailing return
`auto ::ns::X::f(...) -> R` also requires the same return-type binding
after re-entering the class and its namespace. A class member, parameter,
or destination-namespace name can change that binding.
The caller writes the leading `::` for the rooted forms.

The exact class lookup treats an owner's explicit member specializations
as separately editable when the class comes from the moved primary.
A kept class redeclaration, class specialization, or explicit instantiation
still blocks the class move. Member friend declarations require separate
evidence.
The caller checks other names in the retained signature and body
independently (WP-4671).

`respell_namespace_declarator_admissible(&session, terminal, replaced,
target, form)` checks a kept qualified namespace function or variable
declarator under the supplied view (WP-4694). It uses the same
`MemberDeclaratorForm` and edit record. The requested forms are
independent. Unrooted lookup begins at the exact original lexical
site, with the normal shadowing and ambiguity checks. A parenthesized
rooted spelling such as `Box<int> (::ns::f)()` or `int (::ns::v) = 1`
uses the parenthesis as its token boundary and checks the preceding
token for macro invocation. A trailing return uses a rooted
declarator after `auto` and checks each relocated type or template name
and qualifier in the re-entered owner, including shadowing by
parameters. The class member queries use the same return-type rules.
A variable gives `TrailingReturnForm`.

For a class-head name, request an unrooted spelling so the query checks
that spelling in its written context. Clang 19 and 22 accept
`struct ::N::S {}` for an earlier declaration of `N::S`. GCC 16.1
rejects the rooted form and accepts `struct N::S {}`.

For a move with a known paste, `RequalSession::with_placements` accepts
the original-unit locations of the pastes. Each is checked by
`placement_admissible` against the destination opening. A query refuses
if the relative order of an addition and the use can affect its answer
and the session has no exact position for that addition. A fresh
namespace can be placed in its nearest existing parent's opening when
all declarations supplied for its subtree share one known paste point.
The underlying cut and paste must have reliable preprocessing
evidence. Cutting text from a buffer with multiple entered instances
gives `NoEvidence`. At the same offset in kept text, the paste precedes
the qualifier edit. If both are insertions, supply one edit containing
the pasted text followed by the qualifier.

`respell_out_of_line_in_place(&session, terminal, openings, new_root)`
checks a qualified ordinary function or variable definition when a
caller renames selected lexical openings at their original positions
(WP-4645). Use a session with the empty counterfactual and pass the
`Redecl` terminal row. Each selected `NamespaceDef` ID designates the
outermost namespace opening that contains it, including the first
component of a nested-namespace-definition. The caller replaces the
name of that outermost opening with the fresh root name. The query
returns the revised path, which the caller writes with a leading `::`
in place of the definition's qualifier.

`respell_namespace_declarator_in_place(&session, terminal, openings,
new_root, form)` checks the same original-site opening rename and
returns the source edits for one requested namespace member form.
It proves the unrooted leading component has a unique binding at
the site and checks the parenthesized and trailing forms independently.
The return-type lookup can use a proved lookup through the selected
openings and names directly owned by an unchanged namespace.
Unproved names, including possible contributions from a projected
using-directive, give `TrailingReturnLookup`.

The query reads each declaration at its original translation-unit
position. A prior ordinary declaration in a selected opening must own
the definition, and the complete set found by the proposed spelling
must match the original set. A redeclaration of a carried candidate
left in an unselected opening, a missing earlier overload or a
destination root already present in the unit gives
`QualifierUnstable`. The query refuses inline lookup contributions
and using-declarations whose contributed set it cannot prove. The
original lookup can reach the definition's namespace through a
using-directive.

`respell_member_declarator_in_place(&session, terminal, openings,
new_root, form)` uses the same opening plan for an out-of-line class
member definition (WP-4688). It returns the member declarator edit and
the exact range of its old namespace prefix, including a written root
when present. Replace that range with the new path and retain the class
qualifier and member name. For an unqualified class component the range
is empty. Apply the parenthesized and trailing-return edits using the
returned declarator-id and return-type ranges.

Lookup compares the class found in the renamed openings at the original
position with the written class. The member definition may appear at
file scope or in a selected opening that encloses its renamed owner. A
definition in a retained sibling opening gives `QualifierUnstable`.
Class redeclarations left in the old namespace give
`KeptClassRedeclaration`. The class-template proof allows separate edits
to explicit member specializations and refuses kept explicit
instantiations. Friends require separate evidence.

Request each form independently. An unrooted path needs the fresh root
to be free of shadows at the use. Adding a root after a return type uses
parentheses or a trailing return. A named trailing return must keep the
original type after entering the class and the selected namespace
openings. A type binding through a using-directive that the projection
cannot prove gives `TrailingReturnLookup`.

The ordinary namespace query needs editable file text for the selected
opening names and the written declarator-id. The member query also checks
the boundaries and return-type text of its additional edits. Directives
and macro expansions in an opening's body, including an unrelated
reopening, do not invoke the cut-and-paste rules. The queries use the
unit's declaration identities and types to certify the definition's
declarator-id. Check references in the signature and body and uses
elsewhere separately, including argument-dependent lookup from retained
associated namespaces and uses through the old namespace path.

The query checks preprocessing at the real edit offset in the unique
live file instance. A component to be written that is an active macro
gives `QualifierIsMacro(component)`. A written name inside an invocation
gives `InsideMacroInvocation`. Between the first and last token of the
written name, including its `::` tokens, a comment or a phase-two line
splice gives `TriviaInExtent`. Ordinary whitespace is allowed. Adding or
removing a leading `::` gives `QualifierGlues` when the preceding token
could attach to the new spelling or merge with its first token. The
boundary check uses preprocessing tokens, skipping comments.
The trivia check includes the whole terminal name when lookup is for a
prefix row.
The query requires exact-site evidence and can give `NoEvidence`. It
does not compare macro state across possible paste positions.

Lookup of the proposed spelling uses the namespace world after the
supplied edits and only declarations visible at the site. The site uses
the innermost written qualified declaration extent containing the name,
including a distinct extent for each explicit instantiation (WP-4458).
`L` is the declaration's lexical opening in the source, or the
befriending class. `N` is the scope named by the written declarator
qualifier, with aliases resolved and class template-ids designating
the named specializations. A dependent qualifier on an out-of-line
member uses the member's recorded semantic class owner. The declaration an instantiation reuses
does not determine the directive's lexical scope.

| Written position | Lookup scopes |
|---|---|
| Leading type or expression, template head, and arguments within the declarator's qualifier | `L` |
| Template arguments of a named declarator-id, including specialization and instantiation | `L` |
| Operator-function-id template arguments for a specialization or instantiation | `L` and `N` |
| Conversion-type-id | `N` |
| Enum-base | `L` |
| Non-friend suffix, including parameters, defaults, exception specification, trailing return and requires-clause, array bounds, base-clause and initializer | `N` |
| Friend suffix naming a namespace member | `L` and `N` |
| Friend suffix naming a class member, including trailing return and requires-clause | `N`, with a result required in that scope |
| Exception operand of a friend naming a class member | `L` and `N` |
| Operator-function-id template arguments of a qualified friend | `L` for a namespace member, both for a class member |
| Body, including ctor-initializers and enumerators, or a use outside a qualified declaration header | The written reference's enclosing context |

An unqualified declarative head uses its own written opening, including
its function for a block-scope declaration. A block-scope declarator-id
or the leading name or result template-id of a deduction guide cannot
acquire a qualifier (`DeclaratorId`, [temp.deduct.guide]). An opaque enum
declaration likewise requires a simple identifier ([dcl.enum]). The query uses
the written `->` to identify the result template-id. Names in its template
arguments still use the ordinary lookup checks. A qualified non-template
redeclaration in the entity's own namespace gives `GccPortability`,
including an `extern` redeclaration and a definition. An unrooted enum
definition can name its own namespace when each qualifier component names
a namespace directly (WP-4580). A non-template redeclaration may name
the enclosing namespace of its inline namespace from that enclosing
namespace. A primary function template definition, a primary variable
template redeclaration, and a friend function template declaration require
a qualifier that directly owns the template. GCC can reject a primary variable
template redeclaration through an inline parent when another redeclaration
names the same inline parent. A non-defining primary function template
redeclaration also requires direct ownership when the qualifier names the
lexical namespace or one in its inline set. In
these cases GCC can treat an inline parent's spelling as a separate
template or fail to grant friendship to the template in the inline
namespace. A qualified primary function template definition or variable
template redeclaration in its own namespace also gives `GccPortability`.
Ordinary friends and friends naming a function template specialization
can still name an inline parent when the lookup and ownership checks
pass. An explicit function specialization can qualify its template-id
in its own namespace, including in a nested namespace opening such as
`namespace N::M { ... }`. Every using-declarator requires a
nested-name-specifier, including later
entries in a list. A retained class template-id counts as a qualifier.
A using-enum declaration may use an unqualified enum name.
For an unrooted spelling, lookup must find the original declaration
set in every listed scope. The first qualifier component can be
shadowed by the parameters as written in every enclosing template head.
This includes renewed outer heads of out-of-line members and heads of
unqualified partial specializations. A shadow gives `QualifierUnstable`.
The original declaration set comes from the recorded lookup when
there is a single matching context. For alternate contexts the query
replays both spellings, since Clang and GCC can start lookup in different
scopes. A rooted spelling starts at the global namespace and is checked
once. Its ownership check still uses the written opening. A qualifier
whose nominated scope cannot be established gives `NoEvidence` when
that scope is needed for relative lookup. Replaying lookup for the
original spelling can conservatively refuse a class definition written
through an enclosing inline-namespace path (WP-4412).
The operator-function-id rule uses the name's extent as interpreted by
`Frame::lookup_rule`. The extent adjustment stays with that consumer
until the written spelling recorder supplies it.

Using-directives, aliases and inline namespaces participate in the
lookup. When comparing a namespace qualifier, a namespace and an alias
that names it denote the same scope. The terminal must find the same
unambiguous set of declarations as the original spelling, including
overload candidates, as tested before overload resolution. A change
gives `QualifierUnstable`. For a qualified redeclaration, specialization,
friend function or class-template friend, the named namespace must
contain the entity in its own declarations or its inline namespace
set. A using-directive can make a name visible without making it
available for a redeclaration there. The lexical namespace of a
qualified redeclaration or specialization must also enclose the named
namespace. An unqualified redeclaration must name a member of its own
namespace. A kept unqualified full or partial specialization or explicit
instantiation can name a primary template in that namespace's inline set.
Each intervening namespace must be inline. A using-directive cannot
establish this ownership. These checks can give `QualifierUnstable`.

A qualifier spelling change within a mangled signature expression gives
`DependentName` (WP-4445). Itanium mangling can encode the spelling of
a concept-id, dependent template-id or unresolved expression even when
namespace lookup finds the same declaration. This applies to queries on
the terminal as well as its prefix. The index uses the written operands
of template-head and trailing constraints, return and parameter types,
nested function types, array bounds and non-type template arguments. It
also follows alias targets reached from those signature types. A
qualified reference to a single resolved ordinary function can be
edited when lookup still proves the binding. Its mangling names the
function by declaration. Function
bodies, default arguments, default template arguments and the enclosing
function's own exception specification use the ordinary lookup checks.

The query returns `GccPortability` for a rooted class-head or enum-head
name in a definition, including a template definition or specialization
and a query on a prefix of a nested head. A class specialization
definition also refuses a qualifier that names the lexical namespace.
A class declaration without a body can retain either qualification when
its lookup and ownership checks pass. A qualified
variable-template specialization or instantiation that names the lexical
namespace gives the same reason. When a qualified specialization or
function or variable instantiation names an enclosing inline parent, the query reports
`GccPortability` if the parent directly or through inline namespaces holds
the template and the site encloses the template's semantic namespace.
GCC 16.1 checks enclosure against the namespace written in the qualifier.
An explicit class instantiation through that parent still gives `QualifierUnstable`.
These checks apply to both direct ownership and ownership through inline
namespaces (WP-4404).
For an ordinary class or primary class-template definition, qualifying the
name with the lexical namespace gives `GccPortability`. For these definitions
and enum definitions, changing the namespace named by the qualifier gives
`QualifierUnstable` even if ordinary lookup reaches the same declaration
through an inline namespace. Clang 19 and 22 can attach the definition to
the written enclosing namespace and change its symbols (WP-4512).

For a qualifier component of a template directive, a primary function or
variable template redeclaration, or a friend function template declaration,
the query also checks the complete proposed name for the same portability
refusals (WP-4427, WP-4504, WP-4527).
An edit queried on the prefix of a redeclaration or specialization also
requires the complete declarator-id check. A member declarator's namespace
prefix, including one in a friend declaration, may be edited when its first
class qualifier keeps its binding and the rest of the qualified name
remains as written. When the view changes, a member's out-of-line
declaration must still appear in a namespace enclosing the class.
The query gives `NoEvidence` if the view individually adds or removes the
class. For a namespace-scope operator or literal operator declarator,
the check uses the declared name and compares the lookup sets. It can
reconstruct the original lookup from the written site when the route is
incomplete (WP-4512).

Dependent names and source forms without sufficient lookup evidence are
refused. A recorded associated set can affect a call even
when ordinary lookup supplied the winner. The query also refuses a
rewrite that could enable ADL and did not originally have an associated
set.
An edit gives `NoEvidence` when either spelling relies on unrooted lookup
inside a reopening with an omitted inline parent, including nested scopes
in that opening. The written parent can give a different unqualified
lookup from the semantic parent, as in `namespace A::B` when `B` was
declared in `A::I` and `I` is inline (WP-4512).

For an unqualified elaborated type, adding a qualifier gives
`DeclaresTag` if the written use introduced the tag. When all
declarations of the found tag are moved elaborated uses, the refusal is
`FindsMovedTag`. Keeping the spelling can still be checked. For a
declaring elaborated specifier with no written reference,
`RequalSession::tag_refusal_at` reads the separate tag evidence using
the file location. Missing tag evidence gives `NoEvidence`. The exact
path certifies the program produced by applying all of the proposed
edits, including effects on preprocessing
and declaration identity.

###### Retained openings after a namespace split (WP-4697)

`RequalSession::with_retained_openings` projects the retained side of an in-place
namespace split. The plan identifies the renamed lexical openings as for
WP-4645 and a fresh destination root that exists only in the projection.
The session uses the empty `NsCounterfactual`. The other openings of the
source namespace and their declarations keep their original namespace path
and translation-unit positions. Declarations in the renamed openings contribute
at the destination path. Each reopening is partitioned by its lexical opening,
including nested namespace definitions. Each side's first unnamed-namespace
opening carries its own implicit using-directive.
Lookup compares the projected candidate set and declarator ownership against
the original unit's evidence.

The plan can include added namespace-scope using-directives. Each addition
supplies its insertion site, the path to write, whether the spelling is rooted
and the intended namespace's canonical path from global scope. The site must
be at a declaration boundary within one namespace opening or at file scope.
A site within a declaration, within a braced linkage-specification or export
block, a macro expansion or a different source file from the opening is
refused. Look up the written path at
the directive's site in its projected lexical namespace under the namespace-name
lookup rules of [namespace.udir]. In a renamed opening this lookup starts in
the destination namespace. It must find the specified projected namespace.
A missing, ambiguous, or differently bound nomination gives
`DirectiveNomination`. A site whose lexical namespace or translation-unit
order cannot be established gives `DirectiveSite`.
Added directives participate in qualified and unqualified lookup with the same
visibility, transitive closure, inline-namespace and nearest-common-namespace
rules as written directives. They take effect at their supplied position,
before an existing token at that position, in input order for coincident sites.
Each directive's name is resolved after earlier additions and before its own
edge takes effect.

The ordinary insertion and replacement queries and the declarator form queries
use this projected lookup for a retained declaration. Unrooted and rooted
forms are checked independently at the written site. The projected lexical
namespace must still enclose the declarator's owner, and an earlier owning
declaration must remain in the retained namespace ([namespace.memdef]/2,
[dcl.meaning]). A root-qualified spelling can avoid ambiguity induced by a
using-directive and still require a parenthesized declarator-id or trailing
return to separate it from a leading type. Trailing return certification also
compares the return-type lookup after re-entering the projected owner. Macro,
source-boundary and declarator-shape refusals still apply. An affected lookup
or ownership that cannot be proved from exact evidence refuses certification.
The caller checks other names in the declaration and body, the remaining edits
and any later lookups the added directives can affect, including references
whose spelling stays in place — for example, an unqualified leading return type
such as `Local legacy::route::make()` when an added directive makes `::Local`
and `mason::Local` ambiguous.

### 4.4 Redeclaration chains
`RedeclGroup { first: DeclId, latest: DeclId, definition: Option<DeclId> }`
(12 B), shared by all redeclarations; each redeclarable payload stores
`prev` and `group`. `first(d)`, `latest(d)`, `definition(d)` are O(1).
For a template declaration (whose payload carries no `RedeclGroup` of its
own), `prev(d)` follows the template's pattern redeclaration chain back to
the previous template (`described_template`), just as `first(d)` and
`latest(d)` do (WP-3781). For a friend function template instantiated from a
class template pattern (`Substituter::friend_function_template`, WP-3897),
`instantiated_from` is recorded only on the instantiated friend template
declaration itself — never on an earlier written namespace-scope declaration
in the same redeclaration chain (`Sema::inst_template` and
`Sema::inst_lexical_class` find the defining friend redeclaration along
`redecls_of`).
Types and template keys refer to `first` (spec/types.md: `Record(first)`),
lookup returns `latest`, codegen emits from `definition`. A redeclaration
merges into its predecessor's group (sema checks compatibility). The
`ODR`-checked "is this the same entity" question is group identity.
Walking a chain (`redecls_of`, `prev` repeatedly) is O(length), so
merging a redeclaration walks it only when the walk can change the
result; otherwise a file of N redeclarations of one entity is O(N²)
(spec/landed/abi/WP-1076.md).

**Context, predecessor, and namespace invariants on redeclarations (WP-4235):**

- **Acyclic `prev` chains:** for every declaration `d`, following `Ast::prev`
  always terminates, acyclic, at the entity's first declaration in the
  translation unit (`Ast::first(d)`).
- **Qualified redeclarations/definitions** written at file scope or in an
  enclosing namespace's opening (functions, variables, classes, opaque
  enumerations, and templates of each — including when the entity lives in an
  inline namespace of the qualifier, e.g. `int L::iv = 3;` or `struct L::C {};`
  for `L::v1::*`):
  `DeclArena::lexical_ctx(d)` is the enclosing lexical declaration context
  where `d` is written (`TranslationUnit`, the enclosing namespace opening, or
  an enclosing `extern "C"` `LinkageSpec` block); `Ast::prev(d)` is `Some(p)`
  naming the declaration `d` redeclares (never `None`); and
  `Ast::enclosing_namespace(d)` is the entity's own primary namespace (the
  inline namespace `v1` when the entity is declared in an inline namespace).
  For functions, function templates, variables, and variable templates,
  `Decl::ctx()` also takes `v1`. For tag kinds (`CXXRecord`, `Enum`,
  `ClassTemplate`, and class-template specializations), `Decl::ctx()` keeps
  the written outer namespace `L` following clang's ABI model, while
  `Ast::enclosing_namespace(d)` and lookup routes derive `v1` from the entity
  (`Ast::first(d)`). For an out-of-line unscoped enumeration definition
  `enum L::E : int { le };`, `Ast::enclosing_namespace(E)` is `v1`, while
  an unscoped enumerator `le` is injected into `L` only (matching lookup and
  routes, where `L::v1::le` is ill-formed), so `Ast::enclosing_namespace(le)`
  is `L`; scoped enumerators (`enum class L::SE : int { se0 };`) and nested
  classes/members of `struct L::C` report `v1`.
- **Friend declarations** inside a class `C`:
  - For a friend function or non-dependent friend class template redeclaring
    an entity already declared in its namespace,
    `DeclArena::lexical_ctx(d) == Some(C)`, `Ast::prev(d)` is the earlier
    declaration, and `Ast::enclosing_namespace(d)` is the entity's primary
    namespace.
  - For a friend's first declaration (`friend int f();`, `friend struct X;`,
    `template <class T> friend struct Y;`), `DeclArena::lexical_ctx(d) == Some(C)`
    and `Ast::prev(d) == None`; it declares a new entity in the innermost
    enclosing non-class scope (`Ast::enclosing_namespace(d)`), invisible to
    ordinary lookup until declared at namespace scope (a later namespace-scope
    redeclaration links its `prev` back to it).
  - For a non-template friend class naming an already-declared class
    (`friend struct FC;`, `friend struct ns::FC;`), sema makes no new class
    redeclaration: it reuses the existing `CXXRecord`, emits only a
    `DeclKind::Friend` in `C` (`ctx == Some(C)`) targeting that record type,
    and records a `written_refs` row on the written `FC` resolving to the
    existing class (with its qualified route when qualified, just like any
    other use).
- **Block-scope function declarations and `extern` variable declarations**
  (`[dcl.meaning.general]/3.5`, `[basic.link]/6`):
  `DeclArena::lexical_ctx(d)` is the enclosing function (never a namespace
  opening or `TranslationUnit`). `Ast::enclosing_namespace(d)` is the innermost
  enclosing primary namespace (including when `d` is the entity's first
  declaration in the translation unit). `Ast::prev(d)` is the most recent
  earlier declaration of the same entity per `[basic.link]`, which may be
  hidden by an intervening local declaration or may be a block-scope
  declaration in a different function; when no earlier declaration exists,
  `Ast::prev(d) == None`.
- **Reopened namespaces:** for a redeclaration `d` in a subsequent opening `O`
  of namespace `N`, `DeclArena::lexical_ctx(d)` is `Some(O)` (or an enclosing
  `extern "C"` `LinkageSpec` block inside `O`), `Ast::prev(d)` links to the
  prior declaration, and
  `Ast::enclosing_namespace(O) == Ast::enclosing_namespace(d) == Ast::first(N)`.
  Tested in `crates/kiln_parse/tests/written_refs/namespace_routes.rs`
  (`wp4235_*`).

### 4.5 Linkage and language linkage (WP-2025)
`kiln_ast::linkage` computes both, from the `Ast` alone, so that sema,
mangling, reflection and tooling clients (which read the `Ast` after the
translation unit, when sema is gone) ask one computation:

- `Ast::formal_linkage(d) -> Linkage { None, Internal, Module, External }`
  is the language rule of [basic.link]/3-6 (clang
  `NamedDecl::getFormalLinkage`), without declared-type or
  template-argument weakening. A variable, function, named class or
  enumeration (or one with a typedef name for linkage purposes), template
  or concept at namespace scope is internal in an unnamed namespace or
  when `static` (or a non-template, non-volatile `const` variable that is
  not `inline`, `extern`, attached to a named module or of C language
  linkage), module when attached to a named module and not exported, else
  external. A member takes its class's linkage. A local entity has none,
  except a block-scope function declaration or `extern` variable, which
  has its first declaration's ([basic.link]/6). When it is the first, it
  declares a member of the innermost enclosing namespace
  ([dcl.meaning.general]/3.5), so [basic.link]/4 makes it internal in a
  function of an unnamed namespace (`namespace { void g() { extern int v;
  } }`; WP-2623) and external otherwise, whatever its function's linkage
  (`static void g() { extern int v; }` declares an external `v`).
  **`extern "C"` in an unnamed namespace** (WP-2624): a function or
  variable whose target scope is a namespace (a block-scope `extern` one
  included) and whose first declaration is in an `extern "C"` context
  keeps external linkage (and C language linkage) in an unnamed
  namespace. This follows clang (`getLVForNamespaceScopeDecl`,
  `getLVForLocalDecl`), not the letter of [basic.link]/4 as CWG 1113 and
  CWG 1603 left it (every name in an unnamed namespace is internal, and
  [dcl.link]/1, /4 then give it no language linkage), which GCC 16.1
  follows (internal; a local symbol that keeps the C name; distinct from
  a global `extern "C"` entity of the same name). Kiln takes clang's
  model because its sema already does (such a declaration is one entity
  with a global `extern "C"` declaration of the same name, CWG 14), and
  its symbol is clang's (an unmangled external name).
  `Ast::extern_c_escapes_unnamed_namespace` owns the exception;
  `Ast::formal_linkage`, `Ast::linkage`, `Ast::is_extern_c` and the
  mangler's `has_internal_linkage` all read it. A namespace is internal
  when unnamed or inside an unnamed one, and external otherwise (including
  the global namespace `TranslationUnit`). Anything else (an alias, a
  data member, an enumerator, a parameter, a deduction guide, a closure
  type, a using-declaration or shadow) has none. Reflection's
  `has_internal_linkage`/`has_external_linkage`/`has_module_linkage` and
  sema's redeclaration and module-exposure checks read `formal_linkage`
  (spec/reflection.md).
- `Ast::linkage(d) -> Linkage` (WP-3899) is the effective / symbol
  linkage (clang `NamedDecl::getLinkageInternal`), starting from
  `formal_linkage` (and `TemplateParamObject` from its type and value)
  and weakening:
  - explicit specializations, partial specializations, and instantiations
    of function and class templates by the template's own linkage, and
    specializations of function, class, and variable templates by the
    linkage of every entity named by their template arguments (for
    variable-template specializations, explicit specializations keep
    their own declared linkage, instantiations take `static` from the
    matched pattern, and only `[[clang::internal_linkage]]` on the
    pattern weakens; template-argument weakening walks recursively
    through compound types, parameter packs, nested specializations,
    template template arguments, pointer / reference / member-pointer /
    reflection / class-type NTTPs and `TemplateParamObject`s, and
    closure types or local classes; a template argument never weakens to
    `Linkage::None`, and the global namespace `^^::`, global namespace
    aliases to non-TU-local namespaces, kept type aliases before
    canonicalization, and `DataMemberSpec` types/annotations match
    `kiln_abi::mangle::reflect`);
  - non-`extern "C"` namespace-scope and class-member functions and
    variables by their declared type (parameter types and non-deduced
    return type for functions; variable type for variables), agreeing
    with `kiln_abi::mangle::is_internal_symbol` and LLVM IR linkage for
    every emitted symbol with linkage.
- `Ast::is_tu_local(d) -> Option<bool>` (WP-3899) implements
  [basic.link]/15-16 bullet by bullet on the finished `Ast`, independent
  of `Ast::linkage`:
  - `Some(true)` for unnamed namespaces (and namespaces inside them);
    entities with internal formal linkage (/15.1.1); entities without
    linkage (including type aliases/typedefs, function parameters, local
    variables/classes/enums, and lambda closures) declared or introduced
    within the definition of a TU-local entity (/15.1.2); namespace
    aliases in a TU-local scope or aliasing a TU-local namespace; unnamed
    types (unnamed classes/enums without a typedef name for linkage
    purposes, and closure types) defined outside a class-specifier,
    function body, or initializer (/15.2); specializations and partial
    specializations of a TU-local template (/15.3) or with a TU-local
    template argument (/15.4, /16, including reflection values, base
    relationships `(D, B)` when `D` or `B` is TU-local per /16.3.2, and
    `DataMemberSpec`s per /16.3.3), and members of TU-local class
    template specializations; and `TemplateParamObject`s whose type or
    value is TU-local (/16).
  - `Some(false)` when none of /15.1-15.4 applies (e.g. locals inside a
    non-TU-local function, a lambda in the initializer of a non-TU-local
    variable, a namespace-scope variable or function with external formal
    linkage whose declared type names a TU-local type — an exposure, not
    TU-local — and non-entities such as data members and enumerators).
    Note: /15.5 (specializations whose declaration or body is a module
    exposure) requires sema's exposure state and is not checked here.
  - `None` when undecidable on the AST (e.g. a cyclic dependency, an
    unpopulated `DataMemberSpec` description, an unevaluated/dependent
    template argument expression or type, or an unknown lifetime-extended
    temporary).
- `Ast::is_extern_c(d)` is clang's `isExternC`, the symbol view mangling
  and codegen read (`kiln_abi::mangle::is_extern_c` delegates): the
  first declaration is lexically inside an `extern "C"` linkage
  specification, the innermost one deciding (through enclosing
  functions and classes: a block-scope `extern` declaration in an
  `extern "C"` function has it), it is no class member, no member-like
  constrained friend ([dcl.link]/5) and has no internal linkage. A
  function or variable in an unnamed namespace first declared in an
  `extern "C"` context keeps it, as in clang (above), a block-scope
  `extern` one in an `extern "C"` function included. In C every function and
  variable with linkage has it.
- `Ast::is_file_context(d) -> bool` (WP-3945; `crates/kiln_ast/src/linkage.rs`):
  true when `d`'s semantic context (`ctx`) is a `Namespace` or
  `TranslationUnit` (or `None`, i.e. `ast.tu`), looking through
  `LinkageSpec` (`extern "C"` / `extern "C++"`) and `Export`
  (`export { ... }`) blocks; bounded to `MAX_CTX` steps. Returns `true`
  for global/namespace declarations, declarations inside namespace-scope
  `extern "C"` or `export` blocks, namespaces, `ast.tu`, and unqualified
  hidden friend functions (whose semantic context is the enclosing
  namespace); returns `false` for class members (including out-of-line
  definitions), function parameters/locals/block-scope `extern`s,
  enumerators (whose semantic context is the `Enum`), and `Friend`
  nodes. `kiln_abi::mangle` delegates to it.
- `Ast::is_anonymous_namespace(ns) -> bool` and
  `Ast::is_inline_namespace(ns) -> bool` (WP-3935; `crates/kiln_ast/src/linkage.rs`):
  per-entity namespace predicates for tooling clients.
  `is_anonymous_namespace(ns)` is true when `ns` is an unnamed namespace
  (`NamespaceData::ANONYMOUS`). `is_inline_namespace(ns)` is true when
  `ns` is a `Namespace` whose original definition (`Ast::first(ns)`)
  carries `NamespaceData::INLINE` ([namespace.def.general]/3: every
  reopening inherits the original definition's inlineness; distinct from
  `Ast::written_inline(ns)` in §19.4, which reports whether the `inline`
  keyword was written on that specific opening), and `false` for
  non-namespaces (including `TranslationUnit` and `NamespaceAlias`).
  `AstBuilder::is_inline_namespace` delegates to it.
- `Ast::language_linkage(d) -> LanguageLinkage { Cxx, C, None }` is
  [dcl.link] for tooling clients: `C` when `is_extern_c(d)` (and `d`
  has linkage), `Cxx` for any other function or variable whose name has
  external linkage, `None` for everything else (types, namespaces,
  templates, data members, enumerators, parameters, local variables,
  deduction guides, names with internal or module linkage:
  [dcl.link]/1 gives a language linkage to functions and variables with
  external linkage only). A redeclaration answers its first
  declaration's ([dcl.link]/6). A static data member or member function
  in an `extern "C"` block is `Cxx` ([dcl.link]/5).

Nothing is stored: each query walks the context chain (bounded) and
reads the payloads. Tests: `crates/kiln_parse/tests/using_linkage.rs`,
`tests/conformance/basic.link/local-extern-unnamed-namespace-ir.cpp`,
`tests/conformance/dcl.link/extern-c-unnamed-namespace-ir.cpp`,
`tests/conformance/meta.reflection.queries/linkage-block-scope-extern.cpp`,
`tests/conformance/meta.reflection.queries/linkage-extern-c-unnamed-namespace.cpp`.

### 4.6 Declaration order (WP-3900)

The declaration arena is append-only (§2), so `DeclId` order is the
order in which sema made the declarations. For tooling clients (a
client asking "was `D` declared before this using-directive?") it is
also the order of the declarations' loci, within this class:

**The ordered class.** The written declarations of the translation unit
(the declarations with a §19 row, `-fkiln-decl-extents`), excluding the
exemptions below. Namespace- and block-scope declarations of every kind
are in it: namespaces, aliases, using-directives and -declarations,
variables, functions, their parameters and locals, classes and
enumerations (their own declarations; their members are inside their
bodies), templates and their parameters, concepts, structured bindings,
the declarations of lambdas' bodies. `Ast::decl_order(sm)` (a
`DeclOrder`, in `kiln_ast::decl_order`, built from the §19 table in one
walk) answers `contains(d)`: `d` has a row, this unit owns it, and it is
none of the exemptions; `Ast::in_decl_order(d, sm)` is the one-off form.

**The guarantee.** For two declarations `a` and `b` of the ordered
class, `a < b` exactly when `a`'s locus ([basic.scope.pdecl]) precedes
`b`'s in the translation unit. Sema makes each declaration at its
locus:

- a declarator's declaration immediately after its complete declarator,
  before its initializer, trailing requires-clause or body: its
  parameters, the classes an elaborated-type-specifier in it declares
  and the declarations in its default arguments, `noexcept` operand and
  trailing return type precede it (`void f(struct Q*, int a = [] { int
  k = 0; return k; }())`: `Q`, the first parameter, `a`, `k`, `f`), and
  a variable precedes the declarations in its initializer;
- a class, enumeration, namespace or concept immediately after its name
  (a class's simple-template-id included): the declarations in a
  base-clause, an enumeration's body or a concept's
  constraint-expression follow it (a concept is made at its name, out
  of lookup until its definition is complete, WP-3900);
- a template parameter after its complete template-parameter
  ([basic.scope.pdecl]/9): the declarations in its default argument
  precede it (it is made after its default, WP-3900); a template's
  parameters precede the templated declaration;
- an enumerator after its enumerator-definition, an alias-declaration
  after its defining-type-id, a namespace alias, a using-directive, a
  `static_assert` and a consteval block at their end: the declarations
  in them precede them (sema makes a `static_assert` and a consteval
  block from their finished condition, a consteval block's body being
  that of its synthesized lambda);
- a for-range-declaration's variables (and an expansion statement's)
  after the for-range-initializer ([stmt.ranged]/1, [stmt.expand]).

Macro expansions change nothing (the tokens reach the parser in order:
`#define M using namespace al; struct A {};` then `M` gives `al` < the
directive < `A`). Comparing two `DeclId`s is O(1); the client needs no
position.

**Exemptions** (each confirmed by the investigation, WP-3900;
`DeclOrder::contains` is false for each):

- *Class bodies.* Member function bodies, default arguments, default
  member initializers and exception specifications are parsed when the
  outermost class completes (spec/parse.md §2.4), default member
  initializers before the member function bodies written above them, so
  their declarations (locals, using-directives, lambdas' locals, a class
  an elaborated-type-specifier in a late-parsed default argument
  declares at namespace scope) follow members written after them. Every
  declaration written in a class body is exempt.
- *Trailing requires-clauses.* A function's trailing requires-clause is
  parsed before sema makes the function, since it takes part in
  matching redeclarations ([basic.scope.scope]/4), so the declarations
  in it (a requires-expression's parameters, lambdas' declarations, a
  class an elaborated-type-specifier there declares) precede the
  function and its template although its locus is before them: `void
  f(T t) requires requires(T u) { f(u); }` gives `t` < `u` < `f`. The
  declarations written from the start of the clause's expression to the
  function's body (or the end of its declaration) are exempt; the
  function itself is not.
- *Enum-bases.* A named enumeration's enum-base is parsed before sema
  makes the enumeration, since its fixed underlying type takes part in
  matching redeclarations, so the declarations in it precede the
  enumeration although its locus is before them (`enum E :
  decltype(sizeof(struct Q*)) {}`: `Q` < `E`). The declarations written
  between the enumeration's name and its body are exempt; the
  enumeration is not.
- *Specializations.* An explicit specialization or explicit
  instantiation of a class, function or variable template, or of a
  member of a class template specialization, is keyed by the
  specialization's `DeclId` (§19.1 "Keys"), which an earlier use may
  have made (`S<int>* p;` before `template <> struct S<int> {};`).
  Likewise a declaration written again under one `DeclId` (a repeated
  specialization declaration, a repeated opaque enumeration
  declaration): only its first row is ordered.
- *Labels.* A label first named by a `goto` before its definition is
  declared at the `goto`. The table does not say which came first, so
  every label is exempt.
- *Imported declarations.* Declarations an imported module or header
  unit owns (`ModuleTable::owner(d).unit != 0`) are made when the
  import builds them, in the image's record order (§19.7 `unordered`).

Outside the class, and not written: implicit declarations (special
members declared lazily at first use, implicit deduction guides,
builtins and library builtins declared at first call), instantiations
and their members (an instantiated function's using-directives and
locals included), and the declarations an error recovery skipped have
no row and no place in the order. Not suspects: tentative parsing
declares nothing (spec/parse.md §2.1: the disambiguation scanner only
classifies names), and a PCH snapshot restores its prefix's
declarations before the main file's, in their own order.

**The verifier.** `DeclOrder::violations` (`Ast::decl_order_violations(sm)`)
walks the §19 rows in `DeclId` order, skipping the declarations
`contains` rejects (it checks labels as below). From each row it bounds
where the declaration's locus can be, in translation-unit order
(`decl_order::tu_position`: the `#include` chain down to the file
location, the expansion point for a macro token):

- exactly, for the kinds whose locus is a token: a class, enumeration,
  namespace or concept at the end of its name; a template parameter,
  enumerator, alias-declaration, namespace alias, using-directive,
  `static_assert` or consteval block at the end of its row; a linkage
  specification or `export` block at its start;
- between its name (its first token when unnamed) and the start of its
  initializer (a variable), of its trailing requires-clause or body (a
  function), or the end of its row (any other declarator, a
  using-declaration);
- a label at or before its definition's name;
- a structured binding, and a variable whose row ends with neither a
  `;` nor a `}` (`DeclEnd::Other`: a for-range-declaration's, a
  condition's), at or after its name only: the row does not bound a
  for-range variable's locus.

It reports each declaration whose latest possible locus is before the
earliest possible locus of a declaration with a smaller `DeclId`. Its
limits: the tokens of one macro expansion compare equal (their
locations follow the order the expansion allocated them in, not the
order the parser reads them: a macro argument's tokens are not where
its parameter is); a declarator made early or late within its bounds
(a parameter made after its default argument, a variable after its
initializer's first token) is not caught; structured bindings,
for-range and condition variables are checked only against the
declarations after them; labels only against those before them.
`KILN_DECL_ORDER_VERIFY=1` in a kiln++'s environment turns the table on
and reports each violation as the error `kiln internal check failed
(KILN_DECL_ORDER_VERIFY): ...` (`drv_verify_decl_order`), so
`KILN_DECL_ORDER_VERIFY=1 cargo xtask test tests/conformance` checks
every unit of the corpus (WP-3900: no violation over its 8,850 tests).
Tests: `crates/kiln_parse/tests/decl_order.rs` (the repro, the
suspects, each nested locus above and each exemption by `DeclId`, the
class-body exemption, and the checker over corpus directories in CI),
`tests/conformance/decl_extents/order-using-directive.cpp` (the dump
prints rows in `DeclId` order).

## 5. Expressions
### 5.1 Header
```rust
struct ExprNode {        // 20 bytes
    kind: ExprKind,      // u8 (§5.3)
    bits: u8,            // value category (2: prvalue/lvalue/xvalue) | object kind (2: ordinary/bitfield/vector elt)
                         //   | 4 per-kind flags (e.g. part_of_explicit_cast, postfix, arrow, adl)
    deps: ExprDeps,      // u8: TYPE VALUE INSTANTIATION UNEXPANDED_PACK ERROR (+3 spare)
    aux: u8,             // operator / cast kind / literal radix / trait kind
    ty: QualType,        // never a reference type ([expr.type]/1); placeholder builtins for overload sets etc.
    loc: Loc,            // operator / start token location
    a: u32, b: u32,      // operands: ExprId/DeclId/ListId/side-record index, or inline payload
}
```
- Every expression has a type and a value category, *including* in
  templates (dependent expressions have type `Dependent` (builtin 29) or
  a dependent type, and category per [temp.dep.expr] best knowledge).
- **Dependence** (`deps`) is computed at construction from children and
  the node's own rule ([temp.dep.expr], [temp.dep.constexpr]); it is never
  recomputed. `ERROR` propagates from `RecoveryExpr` and error types.
  A variably modified type contributes the `INSTANTIATION` bit of its
  variable length array bounds (`AstBuilder::type_deps`, clang's
  `ArrayType` taking its size expression's dependence): `sizeof(int[w])`
  in a function template is rebuilt by each specialization with its own
  `w`, although `int[w]` depends on no template parameter (WP-1525).
- Inline encodings: `IntegerLiteral` ≤ 64 bits stores the value in `a|b`
  (wider: `a` = `ConstValueId`); `CharacterLiteral`/`CXXBoolLiteral`
  in `a`; `FloatingLiteral` in `a` = `ConstValueId`; unary/cast: `a` =
  operand; binary: `a`, `b`; `CallExpr`: `a` = callee, `b` = args `ListId`;
  `DeclRefExpr`: `a` = `DeclId`, `b` = side index for qualifier/template
  args/found-decl (0 if none); `MemberExpr`: `a` = base, `b` = member decl
  (rare extras in a cold map).
- WP-064 forms, each read through an `ExprArena` accessor
  (`CXXDefaultArgExpr`, `OpaqueValueExpr` and `CXXTypeidExpr` are
  class-feature payloads, below):

  | kind | `a` | `b` / `aux` | accessor |
  |---|---|---|---|
  | `BinaryConditionalOperator` | `ListId` of [common, condition, true arm, false arm] | | `binary_conditional_operands` |
  | `CXXThrowExpr` | operand or none (rethrow) | | `throw_operand` |
  | `StmtExpr` | the `CompoundStmt` | | `stmt_expr_body` |
  | `AddrLabelExpr` (GNU `&&l`, WP-424) | the `LabelDecl` | `cold.end_loc` = the label name's location; a `void *` prvalue; instantiation-dependent in a template's body so each specialization rebuilds it for its own label (WP-444) | `addr_label` |
  | `OffsetOfExpr` | `ListId` of the array index expressions | `b` = byte offset (`u32`); with cold `offsetof_layout` steps (an index that is not a constant, or an offset past `u32`) the value is their sum; cold `offsetof_designator` (non-dependent) or `offsetof_pattern` (value-dependent) keeps the operand type and the designator | `offsetof_value`, `offsetof_layout`, `offsetof_indices`, `offsetof_designator`, `offsetof_pattern` |
  | `CompoundLiteralExpr` | the `InitListExpr` | | `compound_literal_init` |
  | `CXXScalarValueInitExpr` | none | | |
- **`offsetof`'s designator** (WP-2360, for tooling clients). A
  non-dependent `OffsetOfExpr` keeps, in the cold row
  `ColdExprData::offsetof_designator` (`ExprArena::offsetof_designator`),
  the operand type as written (a typedef stays the typedef) and the
  designator as sema resolved it, as `OffsetofNode`s in clang's
  `OffsetOfNode` order: a `Base { class }` (the base class's definition)
  per base class subobject on the path to a member found in a base, then
  a `Field { field, start, end }` per member (one per member of an
  anonymous struct or union chain, outermost first, each at the written
  name's range), and an `Index { position, start, end }` per subscript,
  `position` being its index in the expression's index list
  (`offsetof_indices`, its children). So `__builtin_offsetof(A, y)` and
  `__builtin_offsetof(Bq, q)` over one layout, or a union's two members,
  are different rows with one value. An instantiation's row is its own,
  resolved for its arguments; the pattern, value-dependent, keeps the
  written form in `offsetof_pattern` instead. Nothing in the compiler
  reads the row (the value is `offsetof_value` or `offsetof_layout`'s);
  it is snapshot state (PCH `FORMAT_VERSION` 148). Module images do not
  carry an `OffsetOfExpr` (a body holding one falls back), so they need
  nothing. Test: `crates/kiln_parse/tests/offsetof_designator.rs`,
  `snap_tests::snapshot_round_trip_offsetof`.
- Source ranges are computed (`begin(e)` walks to the leftmost child;
  kinds ending in a closing token store it in their side record or cold
  map); no stored ranges.
- The begin walk costs the depth of a left-recursive chain (a chain of
  N member calls `x.f().f()...`, subscripts, `<<` operators): a client
  that asks for the begin of many nodes of one chain must not walk it
  from each (that is O(N^2) for the chain, WP-2201). Every node the walk
  passes begins where the walk ends, so `Ast::begin_loc_memo` remembers
  the answer for each node of a walk longer than `BEGIN_SHALLOW` (16)
  steps (codegen's debug and call locations, the implicit-conversion
  walk; the Oven's own begin walk does the same), and
  `Ast::begin_loc_known` stops at a node whose begin the caller already
  knows (sema keeps its last four answers, so building a chain one call
  at a time costs O(1) per call; a location needed only for a diagnostic
  or a default argument is found only then). Neither changes a location. Debug
  builds count the steps of the expression walks
  (`kiln_ast::expr::walk_steps`): the chain scaling tests
  (crates/kiln_parse/tests/chain_scaling.rs,
  crates/kiln_codegen/tests/chain_scaling.rs) compare the count at N and
  4N, which a walk repeated per node makes grow 16-fold. A second debug
  counter, `kiln_ast::expr::search_steps` (`note_search_steps`), counts
  searches sema does per element of a run (label and case-value
  searches, the scopes an unqualified lookup visits, lookup-stamp
  fingerprints, rebuilds of the scope stack's walk index; spec/sema.md
  §2.1): crates/kiln_parse/tests/parse_scaling.rs compares walk plus
  search steps at N and 4N for runs of labels and case labels, member
  call chains, `else if` chains, nested classes and closure chains
  (WP-2478).
- **No parent links.** `ParentMap::build(&Ast, root: StmtId)` builds one on
  demand (diagnostics needing context, `-Wparentheses`-style checks).
- **Arena reachability (WP-3771).** `ExprArena` is append-only and
  write-once (§1.2, §2.4), so `ExprId`s stay valid across the TU. Sema
  avoids building discarded conversion nodes on the normal semantic path
  (`Sema::comparison`, `Sema::additive`, `Sema::arith_conditional`,
  `Sema::act_on_cast`, and C-mode `Sema::call_uses_adl` reuse already-decayed
  operands or skip speculative decays; `Sema::expansion_size` and
  `Sema::expansion_runtime_size` count iterating expansion ranges via
  `Oven::prepare_int_eval` / `Oven::evaluate_prepared_int` without allocating
  unattached index literals for integer difference types). However, the arena
  is **not** guaranteed to
  hold only root-reachable nodes; unreachable `ExprId`s may remain from:
  1. **Overload resolution and ADL carriers** (`UnresolvedLookupExpr`,
     overloaded `MemberExpr` with `member_overload`, and `MemberExpr`
     rebuilt by `bind_object_argument` when cv-qualification or
     derived-to-base conversion wraps the object), built while parsing the
     callee before call arguments are known and replaced by the resolved
     reference on non-dependent calls (kept on dependent calls).
  2. **Concept satisfaction, SFINAE, and type-trait probes**
     (`ConceptSpecializationExpr`, `RequiresExpr`,
     `SubstNonTypeTemplateParmExpr`, `OpaqueValueExpr`, `CXXConstructExpr`,
     `BinaryOperator`, and their subtrees), built to check satisfaction or
     well-formedness (`__is_constructible`, `__is_invocable`, etc.) and
     discarded while keeping the boolean result.
  3. **Evaluation-only conversions and checks** (non-type template argument
     conversions whose evaluated `ConstValue` is kept in `TemplateArg::Value`,
     P2741 `static_assert` message `.size()`/`.data()` check expressions,
     expansion-statement counting probes — `b != e` and `b + __idx != e` with
     their contextual bool conversions in `count_iterating_range`, non-integer
     difference-type counting literals, and `expansion_more`'s per-element
     `!=` probes in `expansion_count_elements` — and attribute argument
     expressions whose evaluated value is stored on the `AttrNode`).
  4. **Folded `NoOp` casts and error recovery** (replacing an inner
     `ImplicitCastExpr <NoOp>` with a combined one under write-once
     immutability, and discarded operands of `RecoveryExpr`).

  Tooling clients must therefore walk from AST roots (e.g.
  `kiln_ast::dump::written_exprs`, `TypeContext::written_exprs`,
  `Ast::reachable_exprs`) rather than scanning `1..=ast.exprs.len()` raw.
  `Ast::reachable_exprs(&self)` / `Ast::unreachable_exprs(&self)`
  (`crates/kiln_ast/src/reach.rs`) provide the comprehensive root walk for
  validation. Tests: `crates/kiln_parse/tests/orphan_exprs.rs`
  (`repro_constexpr_unsigned_gt_zero`, `repro_non_constexpr_binary_lvalues`,
  `repro_ordinary_call_callee_no_orphan_casts`,
  `c_mode_ordinary_call_has_zero_orphans`, `binary_arithmetic_mixed_signedness`,
  `comparisons_scalar_and_pointer`, `compound_assignments`,
  `conditional_operator_mixed_types`, `c_style_and_const_casts`,
  `cast_builtin_alias_fn_is_rejected`,
  `constexpr_var_reads_and_default_args`, `pointer_arithmetic`,
  `expansion_counting_leaves_no_orphan_literals`,
  `expansion_counting_probes_are_constant_and_recorded`,
  `expansion_non_integer_diff_types`,
  `conformance_corpus_orphan_sweep`).

### 5.2 Value categories ([basic.lval])
`ty` is the type of the expression after [expr.type] adjustment (never a
reference); `lvalue`/`xvalue` are printed in the dump; prvalue is not.
Bit-fields set object kind `bitfield` (codegen and the Oven need the
`FieldDecl` from the `MemberExpr`).

### 5.3 Expression kinds
Names are clang's (the dump prints them). (M2) marks the M2 subset.

| group | kinds |
|---|---|
| literals | `IntegerLiteral` (M2), `FloatingLiteral` (M2), `CharacterLiteral` (M2: kind ascii/wide/utf8/16/32), `StringLiteral` (M2: `StringLitId`, kind), `CXXBoolLiteralExpr` (M2), `CXXNullPtrLiteralExpr` (M2), `UserDefinedLiteral`, `ImaginaryLiteral`, `EmbedExpr` (`#embed`), `GNUNullExpr` (`__null`, glibc `NULL`) |
| names | `DeclRefExpr` (M2), `MemberExpr` (M2), `CXXThisExpr`, `PredefinedExpr` (`__func__`, `__PRETTY_FUNCTION__`), `SourceLocExpr` (`__builtin_source_location`, `__builtin_LINE`...), `UnresolvedLookupExpr`, `UnresolvedMemberExpr`, `DependentScopeDeclRefExpr`, `CXXDependentScopeMemberExpr`, `SubstNonTypeTemplateParmExpr`, `SubstNonTypeTemplateParmPackExpr`, `FunctionParmPackExpr` |
| operators | `UnaryOperator` (M2), `BinaryOperator` (M2; incl. `,` and assignment), `CompoundAssignOperator` (M2; computation types in side record), `ConditionalOperator` (M2), `BinaryConditionalOperator` (GNU `?:`; M2), `ArraySubscriptExpr` (M2), `ParenExpr` (M2), `CallExpr` (M2), `CXXMemberCallExpr`, `CXXOperatorCallExpr`, `CXXRewrittenBinaryOperator` (`<=>`/`==` rewrites), `ParenListExpr` (dependent init) |
| casts | `ImplicitCastExpr` (M2), `CStyleCastExpr` (M2), `CXXFunctionalCastExpr` (M2), `CXXStaticCastExpr`, `CXXConstCastExpr`, `CXXReinterpretCastExpr`, `CXXDynamicCastExpr`, `BuiltinBitCastExpr` (`__builtin_bit_cast`). A named or functional cast whose type as written (clang `getTypeAsWritten`) is not its node type (plus `&`/`&&` by value category) keeps it in the cold `cast_written` map (`Exprs::cast_written_type` / `AstBuilder::set_cast_written_type`; WP-223), for the dump |
| initialization | `InitListExpr` (M2; semantic form, §5.6), `ImplicitValueInitExpr` (M2), `CXXConstructExpr`, `CXXTemporaryObjectExpr`, `CXXInheritedCtorInitExpr`, `CXXDefaultArgExpr` (M2), `CXXDefaultInitExpr`, `CXXScalarValueInitExpr` (M2), `CXXParenListInitExpr` (P0960), `ArrayInitLoopExpr`, `ArrayInitIndexExpr`, `CXXStdInitializerListExpr`, `CompoundLiteralExpr` (GNU; M2), `DesignatedInitUpdateExpr` (C99 designators; `a` = base, `b` = updater `InitListExpr`; WP-196), `NoInitExpr` (an updater slot that keeps the base's value; WP-196) |
| temporaries | `MaterializeTemporaryExpr` (extending decl / `LifetimeExtendedTemporary`), `CXXBindTemporaryExpr`, `ExprWithCleanups`, `OpaqueValueExpr` (M2), `PseudoObjectExpr` (WP-456: `a` = a list `[syntactic, semantics...]`, `b` = the index of the result among the semantics; the node's type, value category and object kind are the result's; the semantics are the `OpaqueValueExpr`s it binds, each before its uses, then the result. Built by `AstBuilder::pseudo_object(syntactic, semantics, result)`; read by `ExprArena::pseudo_syntactic`, `pseudo_semantics`, `pseudo_result`. The syntactic form of the synthesized three-way comparison is a `BinaryOperator` `<=>` of the result's type (`AstBuilder::syntactic_binary`), never evaluated. Dumped as clang: `PseudoObjectExpr` with the syntactic form, then the semantics, as children) |
| memory | `CXXNewExpr` (incl. placement, P2747 constexpr placement new), `CXXDeleteExpr`, `CXXPseudoDestructorExpr` |
| exceptions/RTTI | `CXXThrowExpr` (P3068 constexpr exceptions; M2), `CXXNoexceptExpr`, `CXXTypeidExpr` (M2) |
| traits | `UnaryExprOrTypeTraitExpr` (M2: `sizeof`, `alignof`, `__alignof`), `TypeTraitExpr` (`__is_same`, ..., `__builtin_is_within_lifetime` is a call), `ArrayTypeTraitExpr`, `ExpressionTraitExpr`, `OffsetOfExpr` (M2), `SizeOfPackExpr`, `RequiresExpr`, `ConceptSpecializationExpr` |
| lambdas, packs | `LambdaExpr`, `PackExpansionExpr`, `CXXFoldExpr`, `PackIndexingExpr` (P2662), `CXXUnresolvedConstructExpr` (WP-3724: `a` = argument `ListId`, `aux` bit 0 = braced list form, `cold.cast_written` = written reference type when different from node type (`ExprArena::unresolved_construct_type`), `cold.trait_rhs_loc` = opening `(` or `{` (`ExprArena::unresolved_construct_open_loc`), `cold.end_loc` = closing `)` or `}`; substitution carries the opening delimiter into the rebuilt expression, recording `(` on an instantiated parenthesized aggregate `CXXParenListInitExpr` via `templates.expr_begin` and preserving it across nested `CXXUnresolvedConstructExpr`s, PCH snapshots, and module images with no format bump) |
| coroutines | `CoawaitExpr`, `CoyieldExpr` (WP-351; clang's `CoroutineSuspendExpr`): `a` = a list `[operand, common (the awaiter), ready, suspend, resume, opaque]` (`ExprArena::coawait_parts` → `CoawaitParts`), the type and value category are `resume`'s; `opaque` is the lvalue `OpaqueValueExpr` binding `common` in the three calls, so a visitor walks only the first five (`children`); `aux` bit 0 = implicit (an initial/final suspend point or the `co_await` of a `co_yield`, `coawait_is_implicit`), bits 1-2 = `SuspendKind` `Void`/`Bool`/`Handle` (`coawait_suspend_kind`; `Handle`'s suspend expression is `await_suspend(h).address()`). In a template pattern a `co_yield` is a type-dependent `CoyieldExpr` whose list holds only the operand (`coawait_parts` is `None`) and a `co_await` is a `DependentCoawaitExpr` with `a` = the operand. `coawait_operand` reads the operand of all three. Built by `Builder::coawait_expr` / `dependent_coawait` / `opaque_value_lvalue` |
| constant | `ConstantExpr` (M2; caches the value, §9.2) |
| GNU / builtins | `StmtExpr` (M2), `ChooseExpr`, `VAArgExpr` (WP-171: `a` = the `va_list` operand, `b` = the written type, `cold.trait_rhs_loc` = the type's begin, `cold.end_loc` = the `)`; the node type is the written type without references, always a prvalue; accessor `ExprArena::va_arg`), `AtomicExpr` (`__c11_atomic_*`, `__atomic_*`; WP-154: `aux` = the builtin id (`ExprArena::atomic_op`), `a` = a list of the operands in clang's order `ptr`, `order`, `val1`, `order_fail`, `val2`, `weak`, only those the op takes (`atomic_subs`); the per-op shape is `kiln_ast::decl::builtin::atomic`), `ShuffleVectorExpr` (`__builtin_shufflevector`; WP-282: `a` = a list of the operands as written, the two vectors then the indices (`shuffle_subs`); `aux` bit 0 = the mask is known, then `b` = a raw list of the `u32` lane indices, `u32::MAX` for -1 (`shuffle_mask`); `cold.end_loc` = the `)`; dumped and printed as clang), `ConvertVectorExpr`, `ExtVectorElementExpr` (WP-307/312: `a` = the base vector, or for `->` (`ExprFlags::ARROW`) the pointer to it (`operand`), `b` = the accessor's `Symbol` (`ext_vector_accessor`); for `.` the value category is the base's, a glvalue with `ObjectKind::VectorComponent`; built by `Builder::ext_vector_element`; `kiln_ast::expr::ext_vector_access` decodes the accessor to lane numbers as clang's `getEncodedElementAccess`; dumped `ExtVectorElementExpr '<type>' <accessor>`) |
| reflection (M6) | `CXXReflectExpr` (`^^`: operand type/decl/namespace/expr → `ReflectionId` when non-dependent), `CXXSpliceExpr` (`[: e :]` in expression position; designated entity once evaluated; a dependent `template [: e :] < args >` keeps its arguments in the cold `splice_args` map, `Exprs::splice_template_args`, WP-482) |
| recovery | `RecoveryExpr` (children kept; `ERROR` dependence; type if known) |

**Concatenated `StringLiteral` token locations** (WP-3716; clang's
`StringLiteral::getNumConcatenated` and `StringLiteral::getStrTokenLoc`).
Adjacent string-literal tokens (`"a" "b" MACRO "c"`, `[lex.string]/7`)
form one `StringLiteral` expression whose node `loc` is the first token
and whose `cold.end_loc` is the last token. Every token's location is kept
in source order, always (not gated on `written_refs`):
- **Storage.** Single-token literals store nothing extra (0 bytes in the
  cold table; their single location is the node's own `loc`). Concatenations
  of two or more tokens store a `ListId` of raw `Loc` words in
  `ColdExprData::string_token_locs: ColdMap<ExprId, ListId>` via
  `AstBuilder::record_string_token_locs` (called from
  `Sema::act_on_string_literal`).
- **Macro pieces.** Each piece keeps the `Loc` the preprocessor gave the
  token: a macro location for a token expanded from a macro (whose
  `SourceManager::spelling_loc` is inside the macro definition and
  `expansion_loc` is at the macro invocation), matching clang's
  `getStrTokenLoc(i)`.
- **Paths preserved.** User-defined string literals (`string_udl`, where
  the pieces are rebuilt without the ud-suffix), unevaluated strings built
  as `StringLiteral` nodes (`static_assert` messages, `= delete("...")`,
  attribute string arguments — `extern "C"` produces no `StringLiteral`,
  matching clang's `LinkageSpecDecl`), and template instantiations
  (`Substituter::expr` shares `StringLiteral` nodes, keeping the written
  locations). A `PredefinedExpr` (`__func__`, `__FUNCTION__`,
  `__PRETTY_FUNCTION__`) is not itself a `StringLiteral` (count `0`, empty
  locations); its child `ExprArena::predefined_name(e)` (when
  non-dependent) is a single-token `StringLiteral` at the keyword's `loc`
  (count `1`, `[loc]`), matching clang's
  `PredefinedExpr::getFunctionName()->getNumConcatenated() == 1`.
- **Read API.** `ExprArena::string_token_count(e, lists) -> u32`,
  `ExprArena::string_token_loc(e, lists, index) -> Option<Loc>`, and
  `ExprArena::string_token_locs(e, lists) -> StringTokenLocs<'_>` (an
  `ExactSizeIterator + DoubleEndedIterator + FusedIterator` over `Loc`),
  forwarded on `Ast` as `Ast::string_token_count(e)`,
  `Ast::string_token_loc(e, index)`, and `Ast::string_token_locs(e)`.
  Non-`StringLiteral` expressions return `0` / `None` / empty. `-fdump-ast`
  is unchanged (clang's `-ast-dump` does not print individual token
  locations).
- **Serialization.** Carried by PCH snapshots (`FORMAT_VERSION` 202;
  `ExprArena::check_restored_paths` checks each stored `ListId` is in
  bounds with length `>= 2`) and C++20 module declaration images
  (`IMAGE_VERSION` 111, `COLD_STR_TOKS` bit 19, `F::LocL`, spec/modules.md
  §11.11).
Tests: `crates/kiln_parse/tests/string_token_locs.rs`
(`single_token_string_literal`, `three_tokens_on_one_line`,
`tokens_across_lines`, `macro_piece_in_the_middle`, `mixed_encodings`,
`string_udl`, `unevaluated_strings`,
`template_instantiation_keeps_written_token_locs`,
`predefined_expr_and_func`, `snapshot_round_trip_keeps_token_locs`),
`crates/kiln_driver/tests/front_end.rs`
(`string_token_locs_pch_round_trip`,
`string_token_locs_module_image_round_trip`).

**Reserved expression kinds** (WP-2026). `UserDefinedLiteral`,
`EmbedExpr` and `UnresolvedMemberExpr` are in `ExprKind` but nothing
constructs them: a user-defined literal is a plain `CallExpr`
(spec/sema-overload.md §6.7), `#embed` reaches the parser as the tokens
of its bytes (spec/pp.md), and an overloaded member access is a
`MemberExpr` of type `QualType::OVERLOAD` (§5.10). They are kept for the
same reason as the reserved declaration kinds (§4.2): `0x21 + ExprKind`
is part of the ODR definition hash, and the numbering is stable.


Class-feature payloads (`a`, `b`, `aux` of `CXXConstructExpr`,
`CXXTemporaryObjectExpr`, `CXXInheritedCtorInitExpr`,
`CXXMemberCallExpr`, `CXXThisExpr`, `CXXDefaultArgExpr`,
`CXXDefaultInitExpr`, `MaterializeTemporaryExpr`,
`CXXBindTemporaryExpr`, `ExprWithCleanups`, `CXXParenListInitExpr`,
`ArrayInitLoopExpr`, `ArrayInitIndexExpr`, `OpaqueValueExpr`,
`CXXTypeidExpr` and the named/functional casts) are spec/sema-class.md
§5.1, with typed accessors on `Exprs` (`construct_info`,
`member_call_object`, `lifetime_extended_temporary`, ...). Two flags are
shared `ExprFlags` bits: `ARG_IS_TYPE` (`typeid(T)` as `sizeof(T)`: `a` is
a raw `QualType`) and `HAD_MULTIPLE_CANDIDATES`. There is no `elidable`
construct flag (C++17 guaranteed elision). An `OpaqueValueExpr`'s `a` is
its source expression (or 0), shared by every use. A `CXXMemberCallExpr`
callee keeps the parentheses as written (`(o.f)()`, `((o.*pm))()`,
[expr.call]/1); `member_call_object` looks through them to the
`MemberExpr` or `.*`/`->*` operator, as clang's
`getImplicitObjectArgument` does. A `CXXDefaultArgExpr` used in a
lifetime-extending context may carry its own copy of the parameter's
default argument (cold `default_arg_rewritten`, write-once through
`set_default_arg_rewritten`; dump `has rewritten init`), which
`Ast::default_arg_expr` returns in place of the shared one (WP-1149,
spec/sema.md §7.6a). A `CXXDefaultInitExpr` may carry a copy of the
field's default member initializer in the same map (WP-1177), which
`Ast::default_init_expr` returns in place of the field's. `ExprArena::clone_with_children(e, lists, kids)`
copies one node with new children (same kind, type, flags and cold
payloads) for the structural kinds that rewrite needs, `None` otherwise.
A `LambdaExpr` copy gets a new `LambdaData` side record holding the new
capture initializers and shares the closure type, call operator and body
(WP-2507): the copy is the same lambda-expression, so it has the same
closure type.

**Lifetime-extended temporaries of instantiations** (WP-3271). Every
extended `MaterializeTemporaryExpr` reached from a variable's
initializer names a `LifetimeExtendedTemporary` whose `extending` is
that variable, and no other variable's initializer reaches it: an
instantiation's variables extend their own temporaries, never the
pattern's ([temp.inst]: each specialization's variables are distinct
objects, and so are the temporaries bound to them). This covers every
extending context: a local or static reference and what its initializer
binds (a member subobject of a temporary included), the reference
members of an aggregate, a structured binding's hidden variable, an
inline static data member or variable template specialization, and the
range-based `for`'s `__range` with its P2718R0 temporaries (default
arguments included). The substituter shares non-dependent
subexpressions with the pattern by id (spec/sema-templates.md §5.4);
in the initializer of a variable it instantiates (and of `__range`) it
first copies the spine above each such temporary
(`Sema::unshare_temporaries`): `ExprArena::clone_unextended(mte,
operand)` copies an MTE as a full-expression temporary with no record,
which extension then gives the instantiated variable's own record
(mangled `_ZGR<the specialization's name>_`, as clang). Copying stops
where a new full-expression or unevaluated operand starts (a nested
`ExprWithCleanups`, a `ConstantExpr`, a lambda, a statement expression,
`sizeof`, `noexcept`, a requires-expression, ...). The walk keeps its
own stack, so a tree of any depth is copied (WP-3292: it stopped below
256 levels), as does the walk that finds the temporaries a reference
binds (`Sema::temporaries_bound_by`, `temporaries_in_aggregate`: below
256 levels the temporary was not extended at all). The same copy is
made for an expansion statement's expansion-initializer and
expansion-init-list (WP-3291), whose range variable or element
declarations extend them. Constant evaluation is unchanged: the copies
are the same expressions.

Builtin *functions* (`__builtin_memcpy`, `__builtin_is_constant_evaluated`,
`__builtin_is_within_lifetime`, `__builtin_constant_p`, ...) are ordinary
`CallExpr`s whose callee is a `DeclRefExpr` to an implicit `Function`
decl carrying a `BuiltinId` in its cold data (as clang).

### 5.4 Cast kinds (`aux` of the cast kinds)
Each implicit conversion of [conv] is one `ImplicitCastExpr`; a standard
conversion sequence is a chain (`LValueToRValue` innermost). Kinds
(clang's `CastKind`, C++-relevant subset, stable numbering):

`Dependent`, `NoOp` (qualification, function-pointer `noexcept`,
identity), `LValueToRValue`, `LValueToRValueBitCast`, `LValueBitCast`,
`BitCast`, `ArrayToPointerDecay`, `FunctionToPointerDecay`,
`BuiltinFnToFnPtr`, `NullToPointer`, `NullToMemberPointer`,
`IntegralToPointer`, `PointerToIntegral`, `PointerToBoolean`,
`IntegralCast`, `IntegralToBoolean`, `BooleanToSignedIntegral`,
`IntegralToFloating`, `FloatingToIntegral`, `FloatingToBoolean`,
`FloatingCast`, `DerivedToBase`, `UncheckedDerivedToBase`, `BaseToDerived`,
`Dynamic`, `DerivedToBaseMemberPointer`, `BaseToDerivedMemberPointer`,
`MemberPointerToBoolean`, `ReinterpretMemberPointer`,
`UserDefinedConversion`, `ConstructorConversion`, `ToVoid`, `ToUnion`
(GNU), `VectorSplat`, `NonAtomicToAtomic`, `AtomicToNonAtomic`,
`IntegralRealToComplex`, `FloatingRealToComplex`, `IntegralComplexCast`,
`FloatingComplexCast`, `IntegralComplexToReal`, `FloatingComplexToReal`,
`IntegralComplexToBoolean`, `FloatingComplexToBoolean`,
`IntegralComplexToFloatingComplex`, `FloatingComplexToIntegralComplex`.

Derived-to-base casts store the base path (`ListId` of `BaseSpec`s) in a
side record. Explicit casts carry the same cast kind for their *last*
step; earlier steps are `ImplicitCastExpr` children with the
`part_of_explicit_cast` flag (clang's model; the M2 dump shows one).

### 5.5 Constant results on expressions
Sema wraps each expression that the language requires to be a constant
expression and that is *not value-dependent* in `ConstantExpr { a =
sub-expression, b = ConstValueId }`: case labels, array bounds, enumerator
initializers, bit-field widths, template arguments, `alignas`,
`noexcept(e)`, `explicit(e)`, `if constexpr` conditions, immediate
invocations ([expr.const]) and `[: :]` operands. The value is stored
once, by sema, from `Oven::evaluate`. `static_assert` conditions are not
wrapped (clang compatibility; the result is used immediately and not
needed later). Values of non-constant-context folding (`try_fold`) are
**not** stored in the AST; the Oven keeps its own bounded cache
(spec/oven.md).

### 5.6 Syntactic forms not kept
- `InitListExpr` keeps only the **semantic** form (one initializer per
  element/field in order; `array_filler` for the tail; union active field).
  (clang keeps both forms: ~2× for large initializers; §13 Q7.)
- Templates are the exception (WP-192). A braced list in a dependent
  context is an `InitListExpr` of type `void` holding the clauses as
  written. A designated clause is a `DesignatedInitExpr` (type `void`,
  value category of its initializer, located at its first designator)
  whose designators are in the cold map `designators: ExprId ->
  [Designator]`. A `Designator` is `Field { name, loc }` (loc = the
  name) or `Index { index, loc }` (loc = the `[`; a constant index is
  wrapped in its `ConstantExpr`, a value-dependent one is kept as
  written) or the GNU `Range { first, last, loc, ellipsis }` (WP-193;
  both bounds as for `Index`, dumped `[first ... last]`). `.m = e...` is a `PackExpansionExpr` of the
  `DesignatedInitExpr`, as in clang. A non-dependent designated list in
  a template pattern is analyzed at once, and its written form (the same
  `void` list) is kept in the cold map `syntactic_list: ExprId -> ExprId`
  of the semantic list. Instantiation rebuilds from that written form,
  as clang's `TransformInitListExpr` does from the syntactic form.
  Written forms are shared: the written form of a list nested in a
  designated list is the very node of the inner list's own written form
  (sema keeps the written forms of the lists of one outermost designated
  list by their braces while it is analyzed), so a list nested N deep
  has N + 1 written lists, not one copy of every inner level per level,
  (N + 1)(N + 2)/2 (WP-2478, a quadratic AST before; test
  `crates/kiln_parse/tests/parse_scaling.rs`, `nested_designated_lists`,
  counts the expression nodes at N and 4N). The written form is a DAG
  there; every walk of it (dump, instantiation, the PCH body writer's
  expression memo) handles a shared node.
  Outside templates no `DesignatedInitExpr` is built.
- `ParenExpr` is kept (it changes `decltype` and [temp.over.link]).
- No `CXXRewrittenBinaryOperator` syntactic form
  beyond its one child (the semantic call), no `TypoExpr` (typo correction
  is resolved before the node is built).

### 5.7 New- and delete-expressions (WP-061a)
- **`CXXNewExpr`**: `ty` is the result pointer type (for an array new, a
  pointer to the element type: `int (*)[3]` for `new int[n][3]`).
  - `a` indexes the `news` side table of `NewExtra` records
    (`Exprs::new_extra(e) -> &NewExtra`, `Copy`):
    - `allocated_ty`: the created object's type, or for an array new the
      element type (clang's `getAllocatedType`);
    - `array_size: Option<ExprId>`: the first bound converted to
      `size_t` (an `IntegerLiteral` synthesized from the initializer for
      `new T[]{...}`); `None` for a non-array new;
    - `init: Option<ExprId>`: the semantic initializer (`InitListExpr`
      with `array_filler` for an array, `InitListExpr 'T'` for a scalar
      `{x}`, `ImplicitValueInitExpr` for `()`, or the converted
      expression); `None` for default-initialization;
    - `placement: Option<ListId>`: the converted placement arguments;
    - `operator_new`, `operator_delete: Option<DeclId>`: the allocation
      function and the matching deallocation function (called if
      initialization throws);
    - `type_loc`: the start of the type-id.
  - `aux` is the `NewInitStyle` (`None`, `Parens`, `Braces`;
    `Exprs::new_init_style`).
  - Flags: `GLOBAL` (`::new`), `ARRAY_FORM` (an array new) and
    `PASS_ALIGN` (the allocated type is over-aligned, so the allocation
    function takes `std::align_val_t`).
  - The closing token (the initializer's `)`/`}` or the type-id's last
    token) is in the cold `end_loc` map.
  - Children (`Exprs::children`): array size, initializer, placement
    arguments (clang's order).
  - Dependence: type-dependent only through the allocated type; a
    type-dependent array bound, initializer or placement argument makes
    the new-expression value-dependent, not type-dependent
    ([temp.dep.expr]/3-4; clang's `turnTypeToValueDependence`), so
    `P p(new D(I()))` in a template is not checked as copy-initialization
    at definition time (WP-704; test
    `tests/conformance/temp.dep.expr/new-expression-dependent-initializer.cpp`).
- **`CXXDeleteExpr`**: `ty` is `void`; `a` is the operand (converted to a
  pointer prvalue; `Exprs::delete_operand`); `b` is the deallocation
  function (`Exprs::operator_delete`, `None` for an erroneous operand);
  `aux` bit 0 says it takes the size and bit 1 the alignment
  (`Exprs::delete_passes`). Flags: `GLOBAL`, `ARRAY_FORM` (`delete[]`, or
  an operand that points to an array: clang deletes it as an array) and
  `ARRAY_AS_WRITTEN` (`delete[]` was written). `ARRAY_AS_WRITTEN` and
  `PASS_ALIGN` share bit 6: they belong to different kinds.
- Builders: `Builder::cxx_new(ty, flags, style, extra, loc, end)` and
  `Builder::cxx_delete(operand, operator_delete, flags, sized, aligned,
  ty, loc)`.

### 5.8 Source-location builtins (WP-088)
- **`SourceLocExpr`**: `__builtin_FILE()`, `__builtin_FILE_NAME()`,
  `__builtin_FUNCTION()`, `__builtin_LINE()`, `__builtin_COLUMN()` and
  `__builtin_source_location()` ([support.srcloc.cons]; clang
  `SourceLocExpr`). Built by `AstBuilder::source_loc_expr(kind, ty, ctx,
  loc, rparen)`; `aux` is the `SourceLocKind`
  (`Exprs::source_loc_kind`), `a` the declaration context it appears in
  (`Exprs::source_loc_context`); the `)` is in the cold `end_loc` map.
  A prvalue of `const char *` (`FILE`, `FILE_NAME`, `FUNCTION`),
  `unsigned int` (`LINE`, `COLUMN`) or
  `const std::source_location::__impl *`, with its type's dependence; no
  children.
- **Values** (`exprs.cold.source_loc: ColdMap<ExprId, SourceLocValues>`;
  `Exprs::source_loc_values` / `set_source_loc_values`): sema computes
  them, since it owns the source manager and the function-name printer.
  `SourceLocValues { file, file_name, function: ConstValueId, line,
  column: u32, location: Option<ConstValueId>, at, ctx }`; the
  `ConstValueId`s are interned pointers to string objects kiln makes
  (one per content, role and `ctx`, §5.8.1) and, for `location`, to the
  frozen `__impl` object of that location.
  The key is the `SourceLocExpr` itself (its own location and context),
  or a `CXXDefaultArgExpr` that uses a default argument containing one
  (the call's location and the caller's context, [dcl.fct.default]/9 via
  [support.srcloc.cons]/2), or a `CXXDefaultInitExpr` using a default
  member initializer containing one (the constructor's or the aggregate
  initialization's location and context). Consumers (Oven, codegen) take
  the values of the outermost `CXXDefaultArgExpr`/`CXXDefaultInitExpr` in
  scope that has an entry, else the `SourceLocExpr`'s own.

#### 5.8.1 Kiln-made strings and their makers (WP-3000)
Some string objects no `StringLiteral` of the source spells are made by
kiln: the strings of the source-location builtins (and of
`std::source_location`), reflection's strings, and a contract site's
strings. Each is a `StringLiteral` expression without a location (the
`origin` of every `PtrBase::StringLit` pointer into it), and its maker is
recorded in `exprs.cold.string_maker: ColdMap<ExprId, StringMaker>`:
- `StringMaker::SourceLoc { role, decl }`: the value of `role`
  (`SrcLocRole::File` `__builtin_FILE()` / `file_name()`, `FileName`
  `__builtin_FILE_NAME()`, `Function` `__builtin_FUNCTION()`,
  `PrettyFunction` `function_name()`) of a use evaluated in `decl`.
  One object per (content, role, `decl`): every use whose
  `SourceLocValues` point at the object has that role and that `ctx`, so
  the record of §5.8 lists all of an object's uses. A default argument
  (or default member initializer) evaluated at a use counts as a use in
  the context of the call (or of the construction), as §5.8 records it
  (`Sema::note_default_arg_use`, [dcl.fct.default]/9 via
  [support.srcloc.cons]/2): `void g(const char *s =
  __builtin_FUNCTION())` called from `h()` makes `"h"` with
  `decl = h`.
- `StringMaker::Reflection`: `identifier_of` and the other name queries,
  `symbol_of`, a `meta::exception`'s message and the strings of
  `source_location_of` (one object per content and encoding among
  them).
- `StringMaker::ContractSite`: a contract assertion's file, function and
  predicate text (spec/contracts.md §6.3; one object per content among
  them).

Queries (for embedders): `ExprArena::string_maker(origin)`, and
`Ast::string_maker_of(v)` from a frozen pointer value to `(maker,
origin)`. A literal the source spells (and a predefined `__func__`) has
no maker.

The rule is the language's: nothing ties the identity of these strings
to their contents. [support.srcloc.obs] returns an NTBS and says nothing
of its identity; the builtins' strings are not *string-literal*s, and even
for those [lex.string]/9 leaves whether equal literals share an object
unspecified (they are potentially non-unique objects, [intro.object]/9).
The strings `define_static_string` and `define_static_array` make are
another path (template parameter objects, spec/reflection-values.md §4:
equal contents give one object) and stay shared by content.

The maker is the only difference: kiln-made strings with equal contents
and encoding have one address at run time (codegen's string pool merges
them, `private unnamed_addr`, as clang 19 and 22 emit one `.str` per
content) and are one object to the Oven's pointer comparison and
subtraction (spec/oven.md "Kiln-made strings"), so `f(1) == f(1L)` for
`constexpr const char *f(T) { return __builtin_FUNCTION(); }` is a
constant `true` as in clang 19 and 22 (whose
`getPredefinedStringLiteralFromCache` keeps one `StringLiteral` per
content) and GCC 16.1. A kiln-made string against a literal the source
spells stays a comparison of potentially overlapping literals.
Tests: `tests/conformance/support.srcloc/string-identity*.cpp`,
`meta.reflection.names/string-identity-srcloc.cpp`,
`kiln_parse/tests/string_maker.rs`.

#### 5.8.2 Immediate invocations of a default argument, per use (WP-3278, WP-3279)
An immediate invocation in a default argument or a default member
initializer is evaluated at each use, in the context of that use (CWG
2631; [expr.const]/16, [dcl.fct.default]/5, [class.base.init]/9 in the
working draft). Its `ConstantExpr` belongs to the shared default
argument (or initializer) and has no value of its own
(`constant_value` is `None`; the dump elides it at the declaration). The
values sema found are kept by use:
- **A use with source-location values** (a `CXXDefaultArgExpr` /
  `CXXDefaultInitExpr` with an entry in `exprs.cold.source_loc`, §5.8):
  `exprs.cold.use_imm: ColdMap<ExprId, Box<[UseImmediate]>>`, keyed by
  the use beside its `source_loc` entry. `UseImmediate { invocation:
  ExprId, value: ConstValueId }` is the value of the invocation at that
  use, in evaluation order, the invocations of the default arguments
  and initializers the use's argument uses included (they are evaluated
  in the outermost use's context too). Written once per (use,
  invocation) by sema (`ExprArena::note_use_immediate`); read with
  `ExprArena::use_immediates(u)` / `use_immediate(u, c)`.
- **A use without them**: every use evaluates the invocation the same
  way, so the value is kept once, on the invocation
  (`exprs.cold.default_imm`, `ExprArena::default_immediate_value(c)`).
  It is never the value at a use with source-location values: with
  `void log(unsigned n = len(__builtin_FUNCTION()))` called from `f`,
  `default_immediate_value` of the `len(...)` wrapper is `None` and the
  use's record holds 1.

`Ast::default_use_immediate_value(u, c)` answers for any use: the use's
record when it has source-location values, else `default_imm`. `None`
when sema kept no value: the invocation failed (an error was reported),
its value depends on the evaluation point (`access_context::current()`,
WP-1462), or the use is in a template pattern, or in a body imported
from a module image (images carry the use's location and context, not
its values: codegen evaluates the invocation at the use there). PCH
snapshots carry both maps (`ColdExprData`). The dump prints the value at
the outermost use on the path as the `ConstantExpr`'s `value:` (clang's
rebuilt default argument). Codegen's fold prepass and the Oven
(`Compiler::stored_value`) read these values instead of evaluating the
call again. Tests: `tests/conformance/expr.const/default-arg-immediate-per-use*.cpp`,
`tests/conformance/class.base.init/*default-member-init-immediate-per-use*.cpp`,
`kiln_parse/tests/default_use_immediate.rs`.

### 5.9 Lambdas (WP-075)
- **`LambdaExpr`** ([expr.prim.lambda]; spec/sema-lambda.md): `a` is its
  `LambdaId`, an index into `exprs.lambdas: LambdaArena` (side records
  `kiln_ast::lambda::LambdaData`, `Exprs::lambda_id`); its children are
  the initializers of the closure's capture members, in member order
  (clang `capture_inits`). A prvalue of the closure type. Built by
  `act_on_lambda_end`.
- **`LambdaData`**: `closure` (the `CXXRecordDecl`), `call_op` (the
  call operator, or for a generic lambda the pattern of its template),
  `default` / `default_loc` (`CaptureDefault`), `captures:
  Vec<LambdaCapture>` (kind `This`/`StarThis`/`ByCopy`/`ByRef`, the
  variable — an init-capture's own `VarDecl` —, the member `field`,
  `loc`, pack `ellipsis`, `implicit`, `init`), `inits: Option<ListId>`,
  `body: Option<StmtId>` (also the call operator's body), `lbracket` /
  `rbracket`, the bits `explicit_params`, `explicit_result`, `mutable`,
  and `mangling: LambdaMangling { number, context }` (abi.md §8.9).
  Written by sema while the lambda is open (§2.4: the record is
  completed at `}`), immutable after. (For the exact written extents of the
  `[` / `]` capture list, capture-default, explicit captures, and `,`s, see
  §27.)
- **Closure classes**: `RecordData.lambda: Option<LambdaId>` names the
  same record (`DeclArena::set_closure`); `DefinitionBits::LAMBDA` and
  `LAMBDA_CAPTURES` (a capture-default or a capture). Queries on `Ast`:
  `closure_lambda(record)`, `call_op_lambda(f)` (the call operator or a
  specialization of its template), `closure_invoker(record)`, and
  `closure_thunk(f) -> Option<ClosureThunk>` (`Conversion { target }` /
  `Invoker { call_op }`: the body-less closure members the Oven and
  codegen synthesize).
- **Captured names**: a `DeclRefExpr` to a captured entity carries
  `ExprFlags::REFERS_TO_ENCLOSING` (clang `refersToEnclosingVariableOrCapture`).
- **Closure owners** (WP-2023): `Ast::closure_owner(record) ->
  Option<DeclId>` is the innermost declaration whose source text holds
  the closure's lambda-expression, for tooling clients that key a
  closure as a local type of a declaration; `None` for a record that is
  not a closure. Independent of `LambdaMangling` (that follows the
  Itanium numbering rules; this is set for every closure). The owner is:
  the template parameter, for one in a template parameter's default
  argument or type; the template's templated declaration (the function,
  class, variable or alias), for one in a template head's
  requires-clause; the function, for one in its signature, trailing
  requires-clause or body (a closure in a function body is owned by the
  innermost function whose body holds it, a nested lambda's call
  operator or a local class's member function included, never by a
  block-scope variable; a local class's default member initializer
  belongs to its field); the parameter, for one in its default argument
  or type (a lambda's parameter too, in a function body or not, nested
  lambdas' innermost; WP-2627); the alias (`using A = ...` / an alias template); the variable
  or field, for one in its initializer or type (a default member
  initializer included); the concept, for one in its
  constraint-expression; else the lexical context (a class, a namespace
  or the translation unit, e.g. for a `static_assert`). A
  requires-expression's parameter scope is skipped. Substitution maps the
  pattern's owner where that owner is instantiated (spec/sema-lambda.md
  §3.6). A closure rebuilt while checking a requirement in a deferred
  noexcept-specifier retains the pattern closure's written owner, including
  within lambda bodies in the specifier (WP-4478). Its lexical context is
  the pattern's requires-expression body, whose member list includes each
  rebuilt closure. At Clang compatibility 19 its semantic context supplies
  the ABI numbering; at Clang compatibility 22 it has no mangling number
  (WP-4503).
  Stored in the cold map `ColdDeclData::closure_owner` (own `MemRow`
  "closure_owner"), keyed by the closure record, only where the owner
  differs from the closure's semantic context (`closure_owner_default`,
  the context past a requires-expression body): a closure in a
  function body costs nothing. Decided as §18.3's `enclosing` is: at
  creation from sema's numbering state (`Sema::closure_site_owner`),
  then narrowed by the same marks and claims; a claim narrows only a
  closure whose owner existed at the mark and is not a function whose
  body holds it, and the parser's claims skip the closures substitution
  created meanwhile (an instantiation the declaration's text triggered).
  Template parameters claim closures only (not written references);
  template heads and alias declarations claim their names too, and
  enumerators and `static_assert`s claim names only (§18.3, WP-3143). Carried by PCH snapshots
  (the cold maps are snapshot state; FORMAT_VERSION 124) and module
  images (a lambda record's `owner` word, spec/modules.md; IMAGE_VERSION
  58). Tests: `crates/kiln_parse/tests/closure_owner.rs`.
- Memory: `exprs.lambdas` has its own `MemRow` ("lambdas", captures
  included).

### 5.10 Overloaded member accesses (WP-2020)
A member access whose lookup found several member functions, a member
function template or a static data member template ([expr.ref]/7; `x.f`,
`p->f`, an implicit `this->f`, `p->B::f<int>`) is a `MemberExpr` of type
`QualType::OVERLOAD` naming the first candidate (kiln's
`UnresolvedMemberExpr`). Sema keeps the candidate set for overload
resolution (`ovl.members`, spec/sema-overload.md §2.3) and consumes it
when a call or a target type resolves the access, to a new expression.
The facts of the access's name that resolution and instantiation read
are kept in the `Ast`, for the life of the `Ast` whether or not the
access is ever resolved, so a reader after the TU (a tooling client;
sema is gone) sees them in a template pattern:

- `cold.member_overload: ColdMap<ExprId, OverloadedMember>`, one entry
  per overloaded access (12 bytes): `qualifier: Option<NnsId>` (as
  written; no virtual dispatch, the lookup is in the qualifier's class),
  `template_args: Option<ArgListId>` (the explicit template arguments as
  written, [temp.arg.explicit]/1; recorded when the parser reaches them,
  `set_member_overload_template_args`; dependent arguments make the
  access a `CXXDependentScopeMemberExpr`, which holds them in the
  templates' `expr_nns` / `expr_targs` instead), and `naming_class:
  DeclId` ([class.access.base]/5: the class access is checked in, the
  qualifier's class for a qualified name). Written by sema where the
  access is created (`set_member_overload`) and by the module-image
  importer (spec/modules.md §11.11); the candidates themselves are not
  kept (a reader looks the name up again in the naming class). The
  ordinary `member_extra` of a `MemberExpr` (§5.3) is not used for an
  overloaded access, so its readers are unchanged.
- Query `Ast::member_access_name(e) -> Option<MemberAccessName>`
  (`qualifier`, `template_args`, `naming_class: Option<DeclId>`) for any
  member access: an overloaded `MemberExpr` gives all three, a resolved
  one its `member_extra` without a naming class, a
  `CXXDependentScopeMemberExpr` its qualifier and arguments without a
  naming class; `None` for an expression that is not a member access.
  `ExprArena::member_overload(e)` reads the raw record.
- Snapshots carry the map (§17); memory row `cold.member_overload`.

Tests: `crates/kiln_parse/tests/sema_facts.rs` (a non-dependent object, an
implicit `this->`, `p->Base::f<int>(x)` and `p->Base::f<T>(x)`).

### 5.11 Type operands as written (WP-3589)
**Stability promise.** Each type operand below is kept as written: the
type with the sugar the source wrote (a `decltype(e)` or `typeof(e)`, a
typedef or alias name, an array bound's written expression, a
template-id's arguments as written), not only its canonical type. This
holds in plain code, in a template's pattern and in its instances
(substitution rebuilds the sugar with the substituted expressions), and
across PCH snapshots and module images. A reader walks the operand with
`TypeContext::written_exprs` (spec/types.md §8.4), or an argument list
with `written_arg_exprs`, to reach every expression, and so every call,
written in it. The accessors are part of the promise: dropping one, or
answering with a canonical or completed type where this list says "as
written", is an interface change (docs/AGENTS.md rule 4).

| operand | expression kinds | accessor |
|---|---|---|
| a C-style cast's type | `CStyleCastExpr` | the node's type |
| a named or functional cast's type | `CXXStaticCastExpr`, `CXXConstCastExpr`, `CXXReinterpretCastExpr`, `CXXDynamicCastExpr`, `CXXFunctionalCastExpr` | `ExprArena::cast_written_type(e)`, else the node's type (a glvalue cast's written type is the node's type plus `&` / `&&` by value category; §5.3) |
| a functional cast's type in a pattern (dependent type or arguments) | `CXXUnresolvedConstructExpr` | `ExprArena::unresolved_construct_type(e)` |
| `sizeof` / `alignof` type operand (`__alignof`, `__datasizeof`, `vec_step` the same) | `UnaryExprOrTypeTraitExpr` | `ExprArena::trait_type_arg(e)` |
| type trait operands | `TypeTraitExpr` | `ExprArena::type_trait_args(e)` (a `ListId` of `QualType`s) |
| `typeid` type operand | `CXXTypeidExpr` | `ExprArena::typeid_operand(e)` (`TypeidOperand::Type`) |
| `new`'s allocated type | `CXXNewExpr` | `ExprArena::new_extra(e).allocated_ty` (an array new's element type; its first bound is `array_size`, an expression, §5.7); when a placeholder or CTAD type (`new C<f(1L)> auto(0)`) carried written expressions before deduction, `ExprArena::cast_written_type(e)` keeps the pre-deduction written type (WP-3784) |
| a destructor call's written destroyed type | `MemberExpr`, `CXXPseudoDestructorExpr` | `ExprArena::dtor_written_type(e)` (`ColdExprData::dtor_written_type`, WP-3784, WP-4668): on a destructor `MemberExpr`, stored when the destroyed type contains a written expression (`p->~X<f(1L)>()`, `p->~decltype(f(1L))()`) or when written references are enabled (`has_written_exprs(destroyed) || records_written_refs()`) and preserved across template instantiation without mutating declaration flags; on a `CXXPseudoDestructorExpr`, reads its resolved destroyed type directly (not `QualType::DEPENDENT`); AST dumps stay unchanged |
| a compound literal's type | `CompoundLiteralExpr` | `ExprArena::compound_literal_written_type(e)` |
| a name's explicit template arguments | `DeclRefExpr`, `MemberExpr`; in a pattern `UnresolvedLookupExpr`, `CXXDependentScopeMemberExpr`, `DependentScopeDeclRefExpr` | `ExprArena::decl_ref_extra(e).template_args`; an overloaded member access's `Ast::member_access_name(e).template_args` (§5.10); a dependent name's `TemplateTables::expr_targs` |
| a concept-id's arguments | `ConceptSpecializationExpr` | `ExprArena::concept_spec_args(e)` |

A compound literal of an array of unknown bound (`(T[]){1, 2}`, a GNU
extension in C++) has the type its list completes (`T[2]`,
[dcl.init.aggr]/4) as its node type; the written `T[]` is then kept in
the cold map `compound_literal_written: ColdMap<ExprId, QualType>`
(`AstBuilder::set_compound_literal_written`, recorded only when it
differs from the node's type, like `cast_written`), and instantiation
substitutes the written type (clang `TransformCompoundLiteralExpr` reads
`getTypeSourceInfo`). PCH snapshots carry the map (`FORMAT_VERSION`
187); a module image carries no compound literal yet (an interface
holding one in a body the image writes is replayed from source, which
keeps it); memory row `cold.compound_literal_written`.

Other type operands carry no promise yet: `va_arg`'s type,
`__builtin_offsetof`'s, `__builtin_bit_cast`'s and
`__builtin_convertvector`'s, an array type trait's, a pseudo-destructor
name's, a value-initialization `T()` and a temporary object `T{...}`.
A declaration's type is no operand: spec/types.md §8.4 and
`Ast::decl_written_exprs` cover it (nothing for a deduced variable).

**Written-expression walks and completeness (WP-3784).** Together,
`Ast::decl_written_exprs(d, out)`, `Ast::expr_written_exprs(e, out)`,
`Ast::attr_written_exprs(a, out)`, `TypeContext::written_exprs(q, out)`,
`TypeContext::written_arg_exprs(args, out)`,
`TypeContext::written_nns_exprs(n, out)`, `kiln_ast::dump::for_each_written_expr`,
and `kiln_ast::dump::written_stmts` reach every live, attached written
expression in a unit under its owning declaration or type (all eight
previously-orphaned groups 0–7 below; the remaining unattached/folded arena
nodes are enumerated exhaustively in the table that follows):

| group | written expression | slot | owner |
|---|---|---|---|
| 0 | converted non-type template argument (`S<n::k>`) | `TypeView::TemplateSpecialization`, `args_as_written`, `spec_written_args`, `DeclRefExtra::template_args`, `expr_targs` | owning declaration or type |
| 1 | `noexcept(expr)` on explicit instantiation or friend specialization | `TemplateTables::explicit_inst_types` (`Ast::explicit_inst_written_types(d)`), `ColdDeclData::written_decl_type` on `Friend` (including late-parsed `act_on_friend_exception_spec`, with declarator parameters in scope for `FriendTarget::Type`) | explicit instantiation (`first(d)`) / `Friend` declaration |
| 2 | declarator qualifier template arguments (`int X<f(1L)>::m = 0;`) | `ColdDeclData::decl_qualifier`, `TemplateTables::explicit_inst_qualifiers` (walked via `written_nns_exprs`) | redeclared member / explicit instantiation |
| 3 | `_BitInt(N)` width (direct and via macro `#define SZ f(1L)`) | `TypeView::BitInt::width_expr` (`TypeContext::bit_int_written`) | the type (walked by `TypeContext::written_exprs` and `decl_written_exprs`) |
| 4 | placeholder type-constraint arguments (`C<f(1L)> auto x`, deduced return, `new C<f(1L)> auto(0)`) | `ColdDeclData::written_decl_type` (per-redecl for multi-redecl deduced returns), `ColdExprData::cast_written` on `CXXNewExpr` | variable / function / `CXXNewExpr` |
| 5 | explicit instantiation template-id arguments (`template void g<f(1L)>();`) | `TemplateTables::spec_written_args` / `args_as_written` (walked in `decl_written_exprs`) | explicit instantiation (`first(d)`) |
| 6 | destructor name template arguments (`p->~X<f(1L)>()`) | `ColdExprData::dtor_written_type` (`ExprArena::dtor_written_type(e)`) | `MemberExpr` (walked by `Ast::expr_written_exprs`) |
| 7 | `vector_size` / `ext_vector_type` / NEON / SVE attribute argument | `TypeView::Vector::size_expr` (`TypeContext::vector_written`) | the type (walked by `TypeContext::written_exprs` and `decl_written_exprs`) |

`Ast::decl_written_exprs(d, out)` also walks `Typedef`/`TypeAlias` underlying
types, fixed `Enum` underlying types, `CXXRecord` base specifiers and base
annotations, constructor base-initializer types (`ctor_inits`),
`conversion_spec_target`, `Friend` written types/`FriendTarget::Type`/`FriendForm`/contracts,
`ColdDeclData::alignment` and `explicit_expr`, declaration attributes
(`Ast::attr_written_exprs`, including on `Binding` and `auto`-placeholder
variables), and P3394 annotations (`AnnArena::of_decl`).
`Ast::expr_written_exprs(e, out)` walks every expression's type operands,
qualifiers, template-argument lists, `dtor_written_type`, `cast_written_type`,
`InitListExpr::syntactic_list`, `OffsetOfExpr` (designator, pattern, and layout
indices), `GenericSelectionExpr`, `CXXPseudoDestructorExpr`, `RequiresExpr`,
`PackIndexingExpr` (pack, index, origin, and written forms),
`CXXRewrittenBinaryOperator`, `OpaqueValueExpr`, `CXXReflectExpr` type
operands, `size_of_pack_partial`, and `splice_args`.
PCH snapshots carry all new slots (`FORMAT_VERSION` 207); module declaration
images carry them in `IMAGE_VERSION` 115 (`explicit_inst_types`,
`ExTy::WrittenBitInt`, `ExTy::WrittenVector`, `COLD_DTOR_WRITTEN`, and
`Payload::Friend` in `written_decls`). For group 1 external friend template
specializations (`friend void g<short>(short) noexcept(...)`), `validate_friend`
(`bmi_image/friend.rs`) deliberately carries only `Payload::Friend` targets
declared lexically inside the befriending class, so modules containing an
external friend specialization fall back to token-stream replay, which preserves
`written_decl_type` on the imported `Friend` declaration.

*Exhaustive audit of remaining unattached / excluded arena nodes:* across 3,629
standalone conformance TUs (391,535 expressions with a written extent), 2,252
uncovered written extents remain (0 unclassified; in the 145-TU
`tests/conformance/written_refs/` client suite: 52 uncovered written extents
out of 13,269, with 0 live-in-`reach.rs` nodes missed). Every remaining node
falls into one of ten categories left unattached by design:

| # | category | conformance count | `written_refs/` count | reason left unattached |
|---|---|---:|---:|---|
| 1 | Synthetic NTTP `template_param_arg` (`DeclRefExpr` / `PackExpansionExpr`) | 454 | 3 | Synthesized at a `NonTypeTemplateParm`'s own declaration location for injected-class-name `X<P...>`; never written as an expression. |
| 2 | `GCCAsmStmt` folded `StringLiteral` | 77 | 4 | Inline-asm template, constraint, and clobber strings are interned as `StringLitId` payloads on `GCCAsmStmt`; the parsed `StringLiteral` nodes are discarded. |
| 3 | Attribute / pragma folded scalar or `DeclId` argument | 851 | 0 | Arguments of scalar/resolved attributes (`visibility`, `section`, `target`, `init_priority`, `constructor`/`destructor`, `regparm`, `code_align`, `min_vector_width`, `address_space`, `pass_object_size`, `cleanup`, redeclared `aligned`, statement `clang::annotate`) are folded into scalar/type/decl payloads rather than kept as `ExprId`s. |
| 4 | Lowered / folded builtin expressions (`__atomic_*`, `__c11_atomic_*`, `__builtin_shufflevector`, `__builtin_has_attribute`) | 271 | 0 | Atomic and shufflevector builtins lower to `AtomicExpr` / `ShuffleVectorExpr` discarding the callee `DeclRefExpr`; `__builtin_has_attribute` folds directly to a `CXXBoolLiteralExpr`, discarding its unevaluated subject and attribute arguments. |
| 5 | Thread-safety attribute discarded expressions | 22 | 1 | Parsed with `set_pattern_nodes(false)` solely to populate `written_refs` (§18.8) and intentionally not attached to the AST. |
| 6 | Synthesized `consteval`-block, P3394 annotation, P2741 `static_assert` message, and token-less desugaring probes | 147 | 8 | Synthetic `consteval` block wrappers, P3394 `[[=...]]` `CXXConstructExpr`s, P2741 `static_assert` message `size()`/`data()` probe `MemberExpr`s, range-for `:` ADL `UnresolvedLookupExpr`s, and structured-binding `[` `DeclRefExpr`s. |
| 7 | C99 / GNU designated-initializer array indices, overridden subexpressions, and unwrapped `InitListExpr`s | 124 | 0 | Array designator index literals (`[1 ... 3]`, `.a[1]`), earlier C99 designated initializers overridden by a later designator, and single-element/scalar brace lists (`(int){{5}}`, `f({x})`) unwrapped to their inner expression. |
| 8 | Discarded member-access / overload / conversion / declarator carriers | 149 | 30 | Transient `MemberExpr` / `CXXDependentScopeMemberExpr` / `CXXOperatorCallExpr` carriers replaced during explicit-object call, member variable-template, qualified-member-pointer (`&R::m`), or overload resolution; discarded non-function declarator default arguments (`catch (void (*e)(int = 4))`), transparent `__extension__` wrappers, and rebuilt unknown-bound variable-template refs. |
| 9 | Template / concept / pack / SFINAE / NTTP-conversion trial & canonical-profile expressions | 134 | 1 | Folded `sizeof...(pack)` and `__integer_pack(N)` expansion nodes, fold-constraint normalization/satisfaction probes, synthetic `&` wrappers built during reference-NTTP conversion, and canonical-profile / alias-converted copies intentionally excluded by `TypeContext::written_exprs` (spec/types.md §8.4). |
| 10 | Discarded out-of-line head / friend qualifier / delegating-ctor / `noreturn` sugar | 23 | 5 | Out-of-line constrained member template-head `requires` clauses checked against the class template and dropped, unowned dependent friend template qualifiers, delegating-ctor `decltype(s0)` (no target `TypeId` on `CtorInitKind::Delegating`), GNU `noreturn` rebuilding a `decltype(fn)` prototype, and folded C++11 destructor `noexcept(false)`. |
| | **Total (0 unclassified)** | **2,252** | **52** | |

Tests: `crates/kiln_parse/tests/written_bounds.rs`
`every_type_operand_is_kept_as_written` (each operand in plain code and
in a function template's pattern and instance),
`a_compound_literal_keeps_its_unknown_bound`;
`crates/kiln_parse/tests/written_expr_completeness.rs`
(`group0_converted_nontype_template_arg_reaches_written_expr` through
`group7_vector_size_attribute_argument`,
`group1_dependent_friend_spec_late_noexcept_and_contract`,
`completeness_check_all_groups_zero_orphans` [identity-based `ExprId` check],
`regression_gate_written_refs_corpus_orphans`, `sweep_conformance_orphans`);
`crates/kiln_parse/tests/explicit_inst_nttp_overload.rs`
(`explicit_instantiation_nttp_overload_sets_record_referent_and_have_zero_orphans`,
`partial_spec_and_default_nttp_overload_sets_record_referent_and_have_zero_orphans`,
`member_template_dependent_param_default_stays_dependent`);
`crates/kiln_parse/tests/written_args_image.rs`
(`wp3784_written_expr_slots_survive_module_image_and_pch`);
`crates/kiln_driver/tests/explicit_inst_nttp_carry.rs`
(`explicit_inst_nttp_overload_survives_pch_snapshot`,
`explicit_inst_nttp_overload_survives_module_import`);
`tests/conformance/written_refs/written-expr-owners.cpp`;
`tests/conformance/written_refs/explicit-inst-nttp-overload.cpp`;
`tests/conformance/temp.friend/dependent-friend-spec-late-noexcept.cpp`;
`tests/conformance/dcl.contract.func/dependent-friend-spec-contract.cpp`;
`tests/conformance/ext.vector/same-type-elision-written-expr.cpp`.

## 6. Statements
```rust
struct StmtNode { kind: StmtKind /*u8*/, /* 1 padding byte */ aux: u16, loc: Loc, a: u32, b: u32 }  // 16 bytes
```
A statement has no flags byte: the former `flags: u8` had no reader or
writer and was removed (WP-2026); per-kind bits live in `aux`. Written
extents of statements (first token through last token, including the
terminating `;`) are specified in §26 (WP-3702).

| kind | payload / notes |
|---|---|
| `CompoundStmt` (M2) | `a` = `ListId` of statements; rbrace loc in `b` |
| `DeclStmt` (M2) | `a` = `ListId` of decls |
| `ExprStmt` (M2) | `a` = `ExprId` (an expression statement; the dump elides it, §11) |
| `NullStmt` (M2) | |
| `IfStmt` (M2) | side record `{init, cond_var, cond, then, else}` (optional slots); `aux` = ordinary/`constexpr`/`consteval`/`!consteval`. `if constexpr`'s cond is a `ConstantExpr`; in an instantiation the discarded branch is not instantiated (its slot is empty); in a non-template both are kept and consumers use the constant |
| `SwitchStmt` (M2) | `{init, cond_var, cond, body}`; case list `ListId` (for jump tables / the Oven) |
| `CaseStmt` (M2) | `{lhs ConstantExpr, rhs (GNU range) or none, sub}` |
| `DefaultStmt` (M2), `BreakStmt` (M2), `ContinueStmt` (M2) | |
| `WhileStmt` (M2), `DoStmt` (M2), `ForStmt` (M2) | `{init, cond_var, cond, inc, body}` |
| `ReturnStmt` (M2) | `a` = value; `b` = NRVO candidate `DeclId` |
| `LabelStmt`, `GotoStmt` | `LabelDecl` ids |
| `IndirectGotoStmt` (GNU `goto *e;`, WP-444) | `a` = the target `ExprId`, converted to `const void *` unless type-dependent (`indirect_goto_target`); `b` = the `*` location (`indirect_goto_star`); `loc` = the `goto`. `Ast::indirect_goto_constant_target` gives the label of a target that is `&&l` after implicit casts and parentheses (clang `getConstantTarget`). The dump prints clang's `IndirectGotoStmt` line with the target as its child (`builder.indirect_goto_stmt`) |
| `AttributedStmt` | attrs `ListId` + sub (`[[likely]]`, `[[fallthrough]]`, `[[assume(e)]]`) |
| `CXXForRangeStmt` (WP-089) | clang's desugaring in the `RangeForData` side table: `{init: Option<StmtId>, range: DeclId, begin, end: Option<DeclId>, cond, inc: Option<ExprId>, loop_var: DeclId, body, colon: Loc}` (variables, not `DeclStmt`s; the dump prints each as clang's `DeclStmt`). `begin`/`end`/`cond`/`inc` are `None` in a template pattern whose range or loop-variable type is dependent. `colon` locates the implicit variables and expressions. In C++23 and later (P2718) the temporaries of the range initializer are `extended by Var '__range{d}'` (sema-class.md §5.4); `__range`, `__begin`, `__end` and the loop variable have `VarSpec` `cxx_for_range` (a LATE bit) |
| `CXXExpansionStmt` (WP-447) | `aux` = `ExpansionForm` (dependent / enumerating / iterating / destructuring, bits 0-1) plus bit 2 `EXPANDED`; `b` = the depth of its synthetic template level; `a` = index of an `ExpansionData` side record (`Stmts::expansion_data`): `{init: Option<StmtId>, decl: DeclId (the for-range-declaration, initialized from a `CXXExpansionSelectExpr`), exprs: ListId (expansion-init-list), range_init: Option<ExprId>, body: StmtId (pattern), prelude: ListId (expanded: `__range`/`__begin` or the structured binding `DeclStmt`s), expansions: ListId (expanded: one `CompoundStmt` `{ decl = element; body }` per element), colon: Loc}`. An expanded statement's code is its init, prelude and expansions; the pattern parts stay for the dump only. `break`/`continue` target the whole statement / the current element (spec/sema.md §7.6a) |
| `CXXExpansionSelectExpr` (WP-447, expression) | patterns only: the element of the expansion statement whose level is `a`; `aux` = its form; replaced by the element in each expansion |
| `CXXTryStmt` (WP-100) | `{block, handlers: ListId}` (`try_stmt`, `try_block`, `try_handlers`); `CXXCatchStmt {exception_decl or catch-all, block}` (`catch_stmt`, `catch_var`, `catch_block`). A class-type handler variable's init is a copy from an `OpaqueValueExpr` (`opaque_value_of(ty, vc, loc)`, a builder that makes a sourceless one) |
| `CoroutineBodyStmt` (WP-351) | `a` = index of a `CoroutineBodyData` side record (`Stmts::coroutine_body`) with clang's fixed slots: `body` (as written), `promise`/`promise_stmt`, `init_suspend`/`final_suspend` (implicit `CoawaitExpr`s), `on_exception` (`__promise.unhandled_exception();`, `None` with `-fno-exceptions`), `on_fallthrough` (implicit `co_return;`), `allocate`/`deallocate` (the `operator new`/`delete` calls over `__builtin_coro_size`/`__builtin_coro_free`), `return_value` (`get_return_object()`), `result_decl` (`__coro_gro` when its type is not the return type), `return_stmt` (`return __coro_gro;` converted, or `return get_return_object();` for the same type; `None` for `void`), `return_on_alloc_failure`, `param_moves` (`ListId` of `DeclStmt`s, parameter order). It replaces the function's body (`FunctionData::body`); built only outside template patterns (`Builder::coroutine_body_stmt`) |
| `CoreturnStmt` (WP-351) | `a` = the operand as written (`coreturn_operand`, `None` for `co_return;`), `b` = the promise call `return_value(e)`/`return_void()` as a full-expression (`coreturn_promise_call`, `None` in a template pattern), `aux` bit 0 = the implicit `co_return;` that ends the body (`coreturn_is_implicit`) |
| `GCCAsmStmt` | side record: template `StringLitId`, outputs/inputs `ListId` of `(constraint StringLitId, ExprId)`, clobbers, labels; volatile/goto bits |
| `ContractAssertStmt` (P2900, WP-706) | one contract assertion: a `contract_assert` statement or one `pre`/`post` of a function (spec/contracts.md §4). `a` = the predicate (`contract_cond`), `b` = a postcondition's `ContractResultName` (`contract_result_name`, 0 = none), `aux` bits 0-1 = `ContractKind` (assert/pre/post, `contract_kind`), bits 2-3 = the evaluation-semantic slot (`contract_semantic_slot`; 0 = the translation unit's `Ast::contract_semantic`) |

## 7. Attributes
`AttrNode { kind: AttrKind /*u16*/, syntax: u8 /*[[ ]], GNU, keyword, declspec*/, flags: u8, loc, a, b }`
(16 B). Arguments: `ExprId`s, a `Symbol`, or a side record. Declarations
with attributes have `HAS_ATTRS` and an entry in `decl_attrs: FxHashMap<
DeclId, ListId>`. `AttrArena::has_kind(k)` (whether any node of kind
`k` was ever pushed) is O(1), from a per-kind presence bitset set by
`push`; `Ast::inherited_attr` answers `None` from it without walking the
redeclaration chain (WP-1076). Unknown attributes are diagnosed and dropped (not
stored in `AttrArena`; when `-fkiln-clause-extents` is on, their written
specifier and item extents and target are still recorded in
`Ast::clause_extents` with `attr: None`, §27). Annotations (P3394, `[[=e]]`, WP-481) are not stored as
attributes: an `AttrKind::ANNOTATION` node (`a` = the operand `ExprId`)
lives only between the parser and sema, which moves each into the cold
side table `Ast::annots` (`kiln_ast::annot`: `Annotation { decl, value:
Option<ConstValueId>, loc, written_type, expr }`, 20 B, `AnnId`), keyed
by the declaration it is written on; `value` is `None` while the operand
is dependent. `AnnotArena::of_entity` gathers an entity's annotations
over its redeclaration chain (§4.4). Contract: spec/annotations.md.
`AttrKind::ASM_LABEL` (88): `a` = raw `StringLitId` of the label,
flags bit 1 = inherited from the previous declaration.
`AttrKind::BUILTIN` (89): implicit, `a` = builtin id, invalid location.
`AttrKind::FALLTHROUGH`: flags bit 2 (`FALLTHROUGH_SCOPED`) = written
with an attribute scope (`clang::`, `gnu::`; WP-203).

**Checked marker** (WP-2022, for tooling clients that read the AST after
the translation unit): flags bit 6 (`AttrNode::CHECKED`, any kind) = the
checks of the declaration or statement the attribute appertains to have
run on it (spec/sema.md §4.5 "Checked attributes"), so its argument words
have their checked meaning, not the as-written one. Several kinds are
rewritten by the check: `CLEANUP`'s `a` is the `ExprId` of the argument
as written before and the cleanup function's `DeclId` after;
`VISIBILITY`, `TLS_MODEL`, `CONSTRUCTOR`/`DESTRUCTOR`, `NONNULL` and
`CALLBACK` resolve their arguments likewise. Queries:
`AttrNode::is_checked()`, `AttrArena::is_checked(AttrId)`; sema sets it
with `AttrArena::mark_checked(&[AttrId])`, and `AttrArena::push` sets it
on an implicit node (bit 0), which sema builds in checked form. After the
translation unit every attribute in a declaration's list or an
`AttributedStmt`'s is checked (`kiln_parse/tests/attrs_checked.rs`); a
node no list reaches (one a check replaced or dropped) may not be. An
argument that depends on a template parameter keeps its deferred form
under its per-kind flag (`PRIORITY_DEPENDENT`, `MODE_DEFERRED`,
`SPACE_DEPENDENT`, `ALIGN_VALUE_DEPENDENT`) until instantiation. The bit lives in the existing
flags byte: the node stays 16 B, and the PCH snapshot and the module
image carry it with the flags unchanged in layout.

## 8. Templates (M3; representation fixed now)
### 8.1 Parameters
`TemplateParamList { depth: u16, params: ListId, requires: Option<ExprId> }`
in `templates.param_lists`; each template decl's payload has one. A
template parameter decl's payload is `{depth, index, pack, default,
type-constraint}`; its *canonical* type/name is `(depth, index, pack)`
(spec/types.md §5.3, §8.1).

### 8.2 `TemplLink` (in the payload of every templatable decl, 4 bytes)
```rust
pub struct TemplLink(u32);    // 0 = None; else 3-bit tag (bits 29..=31) + 29-bit index:
    // Pattern(TemplateIndex)       this decl is the pattern of a template decl (index into templates.decls)
    // Specialization(SpecId)       implicit/explicit specialization or instantiation of a template
    // MemberOfSpecialization(MemberSpecId)  member of a class template specialization
    //                              (clang's MemberSpecializationInfo)
    // (tag 4, once DependentFriend, is unused: nothing built it; WP-2026.
    //  A dependent friend template specialization is a Friend, spec/sema-templates.md)
struct SpecInfo {             // templates.specs, 24 bytes
    template: DeclId,         // first decl of the primary template
    args: ArgListId,          // as written (sugared); canonical via spec/types.md §8.3
    kind: SpecKind,           // Undeclared | ImplicitInstantiation | ExplicitSpecialization
                              //   | ExplicitInstantiationDeclaration | ExplicitInstantiationDefinition
    from: DeclId,             // pattern used: the primary template's pattern or a partial specialization
    from_args: Option<ArgListId>, // deduced partial-specialization args
    point_of_instantiation: Loc,
}
struct MemberSpecInfo { instantiated_from: DeclId, kind: SpecKind, point_of_instantiation: Loc } // 12 bytes
```
`instantiated_from(d)` is `SpecInfo.from` / `MemberSpecInfo.instantiated_from`
for decls with a `TemplLink`, and a sparse map for other kinds
(`Field`, `EnumConstant`, `ParmVar`, `Typedef`, `UsingShadow`, local
decls), so every instantiated decl reaches its pattern in O(1).
A member-template parameter whose default is substituted reaches its
pattern through the sparse map in either recording mode (WP-4637).
An unnamed member class (`struct { T x; } m;`, an anonymous struct or
union, nested ones, those of member class templates and partial
specializations) is a `MemberOfSpecialization` of the class it is
instantiated in, exactly as an unnamed member enumeration is
(`ImplicitInstantiation`, its `instantiated_from` the pattern's unnamed
class; clang's `setInstantiationOfMemberClass`), and never a
`Specialization`: it has no `SpecInfo`, no template arguments and no
name of its own (WP-3273). The implicit member object of an anonymous
struct or union and its injected `IndirectField`s reach theirs through
the sparse map.

### 8.3 Specialization keys
One global `specializations: FxHashMap<(DeclId /*first decl of template*/,
ArgListId /*canonical*/), DeclId>` for class, function, variable, alias
(alias specializations are types, not entries) and partial
specializations (keyed by their canonical pattern args; listed per
template in `partials_of: FxHashMap<DeclId, Vec<u32>>`). The template
decl's payload lists its specializations in creation order (dump order,
ast-dump.md §5).

**Per-declaration partial specialization heads (WP-3740).** Each
redeclaration of a class or variable template partial specialization is
its own `DeclId` linked into the partial specialization's redeclaration
chain (`Ast::prev`, `Ast::first`, `Ast::latest`, `Ast::definition`,
`Ast::redecls_of`), built by `AstBuilder::class_partial_spec_redecl` /
`AstBuilder::var_partial_spec_redecl`, with its own `PartialSpecInfo` row
(`Ast::partial_spec_info(d)` returns that declaration's own `params`,
`args`, and `canonical`, analogous to clang's per-declaration
`getTemplateParameters()`). `TemplateTables::partials_of` keeps one slot
per partial specialization in declaration order and updates it in place to
the most recent declaration's row so matching and ordering read the most
recent head at the point of use, while a tooling client reading any
earlier or later declaration sees that declaration's own template
parameter list, requires-clause, and `args_as_written`. Carried by PCH
snapshots (`FORMAT_VERSION` 198) and C++20 module declaration images
(`IMAGE_VERSION` 110, where each redeclaration is its own `ClassSpec`
record with `prev` pointing to the earlier declaration and its own
`ConsRec` head constraint). Tests:
`crates/kiln_parse/tests/redeclared_partial_head.rs`.

**Arguments as written (WP-3016, WP-3142).** The key, `SpecInfo.args`
and `PartialSpecInfo.args` hold the converted arguments (a non-type
argument is its value: `P<T, f(1)>`'s second argument is `1`), which
matching ([temp.spec.partial.match]), partial ordering and the
specialization's identity read. The arguments as written are kept
beside them in one table, `TemplateTables::args_as_written(d)` (clang's
`getTemplateArgsAsWritten`), an `ArgListId` in which a non-type
argument is the expression written (`ArgView::Expr`), never its value,
also when it is instantiation-dependent but not dependent
(`h<sizeof(sizeof(f(T())))>` in a class template stays the expression,
not `8`). It has a row for: an explicit specialization or explicit
instantiation of a class template (the type printer prints these); a
partial specialization of a class or variable template (`d` its
declaration; printed with its converted arguments, as clang's injected
class name); an explicit specialization of a variable template; and
each declaration of an explicit specialization of a function template
that writes `<...>` (namespace or class scope, `d` that declaration),
none for one whose arguments are all deduced. The first declaration's
row stays, except as the class rule above says (clang 19 resets a
class's at its definition). A client reads the written expressions of
any of them with one routine, `TypeContext::written_arg_exprs`
(spec/types.md §8.4). The PCH snapshot carries the table, and so does
a module image (WP-3102): every specialization it lists carries its row
beside the arguments it is matched by, each non-type argument as its
expression section, which the importer builds and never converts or
evaluates (spec/modules.md §11.11 "Arguments as written"); an argument
a section cannot hold leaves that declaration without a row (it then
reads as before WP-3102: the converted arguments only). A partial
specialization of a member template redeclared in an instantiation of
its class ([temp.spec.partial.member]/2, `Sema::member_partial_spec`)
gets the original's row substituted with the enclosing arguments, as
clang's `InstantiateClassTemplatePartialSpecialization` substitutes
`getTemplateArgsAsWritten` (`In<U, f(7)>` in `O<long>` keeps `f(7)`;
WP-3102); none when that substitution fails.

**Per-declaration written arguments of explicit specializations and
explicit instantiations (WP-3766).** `TemplateTables::args_as_written`
holds one clang-compatible slot per declaration (under `-fclang-compat=19`
reset at a class explicit specialization's definition; under
`-fclang-compat=22` keeping the first declaration's). Because a class or
variable explicit specialization or explicit instantiation reuses one
`DeclId` across redeclarations, the other declarations' type sugar
(`__typeof_unqual__`, typedef/`using` aliases, `decltype(...)`) and
non-type argument expressions would otherwise be lost to tooling clients.
`Ast::spec_written_args(d) -> SpecWrittenArgs<'_>` (dereferencing to
`&[(Loc, ArgListId)]`, keyed by `self.first(d)`, with `PartialEq` comparing
slice contents across storage variants) returns the `(name_loc, args)` of
every declaration of `d` that writes a template argument list, in source
order, identically under both `-fclang-compat=19` and `-fclang-compat=22`
(deduced explicit specializations such as `template<> void g(int);` and
deduced explicit instantiations are omitted, while a written `f<>` yields
an entry with an empty `ArgListId`):

- *Overflow storage:* `TemplateTables::spec_written_args:
  FxHashMap<DeclId, Vec<(Loc, ArgListId)>>` is populated only when an
  entity cannot be reconstructed solely from `args_as_written` +
  `DeclNode::loc` (or a function specialization's `redecls_of` chain):
  entities declared more than once, plus variable template explicit
  instantiations and function template explicit instantiations that write
  `<...>`. Single-declaration class explicit specializations and
  instantiations, single-declaration variable explicit specializations,
  and pure redeclared function explicit specializations store nothing in
  the overflow map (`SpecWrittenArgs::One` / `redecls_of`).
- *Class explicit specializations and explicit instantiations* (including
  member class templates): first declaration uses `args_as_written` +
  `DeclNode::loc`; a second or later declaration (forward declarations,
  definition, forward declaration after definition, `extern template` /
  `template` in either order, duplicates, and explicit instantiations
  following an explicit specialization) seeds the first declaration's
  `(loc, args)` into `spec_written_args` before `args_as_written` may be
  overwritten under `-fclang-compat=19` and appends the new `(name_loc, args)`.
- *Variable template explicit specializations and explicit instantiations:*
  a single explicit specialization uses `args_as_written` + `DeclNode::loc`;
  redeclarations and explicit instantiations (`[extern] template T v<args>;`)
  record `(name_loc, args)` in `spec_written_args` without altering
  `args_as_written` or `DeclNode::loc`.
- *Function template explicit specializations and explicit instantiations:*
  each explicit specialization redeclaration already has its own `DeclId`
  with its own `loc` and `args_as_written` (no overflow row needed;
  `spec_written_args` gathers those that wrote `<...>` in source order from
  `redecls_of`, skipping deduced explicit specializations such as
  `template<> void g(int);` while keeping written `f<>` as an empty-list
  entry). An explicit instantiation writing `<...>` seeds any earlier
  redeclarations' written arguments into `spec_written_args` and appends
  `(name_loc, args)`; a subsequent explicit specialization writing `<...>`
  appends to that overflow row. Deduced explicit specializations and deduced
  explicit instantiations (no `<...>`) store nothing.
- *Resolved NTTP overload sets in written arguments (WP-3826):* when a
  non-type template argument names an overload set, function template, member
  pointer (`&C::m`), cast (`static_cast<...>(&g<int>)`), or class-NTTP
  braced initializer (`Box{&C::m}`, `{&C::m}`), overload resolution
  (`[over.over]`) replaces the unresolved `UnresolvedLookupExpr` (or its
  enclosing `&` / braced-init-list) with the resolved `DeclRefExpr` / rebuilt
  `UnaryOperator` / semantic `InitListExpr` naming the chosen declaration,
  and patches the `written_refs` entry at the name's written location to the
  chosen declaration (matching how `static_cast` and `Box{...}` already
  record resolved references). The resolved expression is attached in the
  written argument list (`spec_written_args`, `args_as_written`,
  non-dependent `TypeView::TemplateSpecialization`, `DeclRefExtra::template_args`,
  `MemberExpr::template_args`, `FriendForm::args`),
  walked by both `Ast::decl_written_exprs` and `Ast::unreachable_exprs`
  (`reach.rs`); dependent template-ids keep their written arguments as
  written. Default template arguments in `TemplateTables::defaults` stay
  as their written `UnresolvedLookupExpr` (matching clang and keeping AST dumps
  and PCH/BMI images independent of use order), while their `written_refs` row
  is patched on instantiation when both the default expression and its pattern
  template parameter are non-dependent (and either the template itself is not
  instantiated or the resolved referent is not an instantiated member). During
  speculative function template deduction (`ExplicitArgSubstitution`) and
  default-argument checking, pending `written_refs` resolutions and
  written-expression replacements are captured in transient `Sema::nttp_resolve`
  frames scoped to each frame's own argument expressions (empty at rest across
  all three scratch tables) and committed only for the winning specialization so
  losing overload candidates never clobber the table and nested template-ids
  consume their own entries directly.
- *Persistence:* carried by PCH snapshots (`FORMAT_VERSION` 204 for
  `spec_written_args`; `FORMAT_VERSION` 210 adds transient `Sema::nttp_resolve`
  to `Sema::SNAPSHOT_FIELDS`) and C++20 module declaration images
  (`IMAGE_VERSION` 113: `spec_written_args` section for carried declarations
  and `ExplInst::written_args` for explicit class template instantiations;
  `IMAGE_VERSION` 116 unchanged, with non-integral `ArgView::Value` template
  arguments falling back to kind-2 module replay, which preserves resolved
  written arguments and `written_refs`).

Tests: `crates/kiln_parse/tests/spec_written_args.rs`,
`crates/kiln_parse/tests/explicit_inst_nttp_overload.rs`,
`crates/kiln_driver/tests/spec_written_args_carry.rs`,
`crates/kiln_driver/tests/explicit_inst_nttp_carry.rs`,
`tests/conformance/written_refs/explicit-inst-nttp-overload.cpp`,
`tests/conformance/written_refs/explicit-inst-nttp-template-vs-nontemplate.cpp`,
`bmi_image::written::tests::spec_written_args_round_trip`.

A class-scope explicit specialization of a member function template in a
class template ([temp.expl.spec]/2, CWG 727) is redeclared in each
instantiation of the class as a specialization of the member template
there, its arguments as written substituted (the converted ones when it
has no row; clang's `VisitCXXMethodDecl`), so a non-type argument no
parameter deduces (`h<8>()`) still selects it; its `SpecInfo.from` is
the pattern class's declaration, whose definition it is instantiated
from (clang's member specialization info), the one exception to "an
explicit specialization is never instantiated" ([temp.expl.spec]/7)
for functions. A class-scope explicit specialization of a member class
template is likewise entered in each enclosing instantiation's member
template. Its `SpecInfo.from` points to the written class specialization.
`spec_pattern_class` returns that specialization's definition when
mapping members, just as it selects the matched partial's definition
or the primary's for other instantiations. A class-scope explicit
specialization contributes no parameter level of its own. A template
declared inside it substitutes its own arguments after those of the
enclosing class (WP-3965).

### 8.4 Deduction results, substitution, instantiation stack
- Deduction produces a `DeducedArgs` scratch (a `Vec<TemplateArg>` with
  `Null` for undeduced) owned by sema; the result is interned as an
  `ArgListId` and stored only in the `SpecInfo` it produces. Failed
  deductions store nothing in the AST (diagnostic notes are rendered
  from sema's scratch).
- Substitution creates `SubstTemplateTypeParm` sugar (spec/types.md §5.3,
  open question T3), `SubstNonTypeTemplateParmExpr` (replacement expr +
  parameter decl) and `SubstTemplateTemplateParm` names.
- The **instantiation stack** (for "in instantiation of ... required
  here" notes, depth limits, SFINAE contexts) is sema state, not AST. The
  AST stores the point of instantiation per specialization (above).
- Function body instantiation is lazy (end of TU, or on demand when the
  Oven needs a body: `SemaBridge::ensure_body`, §13 Q2).

### 8.5 Definition-context operator lookup sets (WP-2021)
A unary, binary or compound-assignment operator expression with a
type-dependent operand, built in a template, and a fold-expression (its
operator; WP-2625), keeps the non-member
operator functions the unqualified lookup of its operator name (and of
its rewritten forms' names for `==`, `!=`, `<`, `>`, `<=`, `>=`,
[over.match.oper]/3.4) found at the definition ([temp.dep.candidate]/1,
[over.match.oper]/3.2; clang's `UnresolvedLookupExpr` callee). Its
instantiation uses that set plus argument-dependent lookup, never a new
unqualified lookup (spec/sema-templates.md §3.5 "Operators"). The set is
`Ast` state, kept for the life of the `Ast`:

- `templates.oper_lookups: kiln_ast::oper_lookup::OperLookups`, insert-
  only: per expression (`ColdMap<ExprId, OperSetId>`, map name
  `oper_lookup`) and per statement (`ColdMap<StmtId, OperSetId>`, map
  name `oper_lookup_stmt`, for dependent `CXXForRangeStmt` and coroutine
  template body statements carrying the `operator co_await` set for
  implicit `initial_suspend`/`final_suspend`, WP-3888) an interned set
  of `OperCandidate { decl, found }`
  (`found` is the `UsingShadow` through which lookup found `decl`, else
  `decl`), in lookup order. Sets are interned by content (one `Vec` of
  spans into one `Vec` of candidates, and a content-hash index), so the
  many `os << x` of a header's templates share one set of `operator<<`.
  An empty set is a lookup that found nothing (the instantiation has
  ADL only) and differs from no entry (the expression is not a dependent
  operator expression; `=`, `[]`, `()` and `->` have no non-member
  candidates and record nothing; a dependent operator or fold none of
  whose operands can instantiate to a class or enumeration type — e.g.
  `T * != T *`, `T * += int`, or a fold over `int`/`bool` — can never
  trigger `[over.match.oper]/1` and records nothing either, matching
  §18.13.6, WP-3717, except for dependent `co_await`/`co_yield` (where
  `await_transform`/`yield_value` can produce a class awaitable from any
  operand type, WP-3805) and binary folds over `->*` (where an
  intermediate built-in `p ->* m` on pointer and pointer-to-member
  operands can yield a class or enumeration lvalue for a later `->*`,
  WP-3842); likewise every `&&` and `||` on a constraint's
  normalization spine — top-level and parenthesized requires-clauses to
  any nesting depth, concept definitions, nested requirements, and
  substituted/instantiated constraints — is built via
  `act_on_constraint_binary` and records nothing, §18.12.4.1, WP-3775).
  A dependent expression that a
  substitution rebuilds, still dependent (a generic lambda's body or a
  partially expanded fold), shares the set of its pattern.
- Query `Ast::dependent_oper_candidates(e) -> Option<&[OperCandidate]>`;
  `OperLookups::set_of(e)` gives the interned id (equal ids are equal
  sets), `OperLookups::span(id) -> SetSpan { start, len }` where its
  candidates are in the candidate array (public, WP-2477, for tooling
  clients that keep sets by position).
- Written by sema at the expression (`note_dependent_oper`,
  spec/sema-overload.md §2.6) and by the module-image importer, which
  carries the set with the expression (`COLD_OPER`, spec/modules.md
  §11.11). Snapshots carry the table; the hash index is rebuilt on the
  first intern after a read (§17). Memory rows `templ.oper_lookup`,
  `templ.oper_sets`, `templ.oper_cands`, `templ.oper_index`.

Tests: `crates/kiln_parse/tests/sema_facts.rs`,
`crates/kiln_parse/tests/constraint_spine_lookups.rs`
(`dependent_operator_definition_set`, `fold_operator_definition_set`),
`oper_lookup.rs` unit tests,
`tests/conformance/module.interface/image-oper-lookup-run.cpp`.

### 8.6 Pattern mem-initializers (WP-3026)
A constructor defined in a template (a member of a class template, of a
member class of one, a constructor template, a member template of a
class template) is not checked as a whole at its definition: its
mem-initializers are kept as written and resolved again by every
instantiation ([temp.res.general]/6, [temp.dep]). They are `Ast` state,
one record per such constructor definition, and Sema's instantiation
reads that record and nothing else:

- `templates.pattern_mem_inits: ColdMap<DeclId, PatternMemInits>` (map
  name and memory row `pattern_mem_inits`),
  keyed by the constructor definition. Query
  `Ast::pattern_mem_inits(ctor) -> Option<&PatternMemInits>`; written
  once (`AstBuilder::set_pattern_mem_inits`) at the end of the
  ctor-initializer by Sema and by the module-image importer.
- `PatternMemInits { colon, failed, inits }`: `colon` is `Some` of the
  `:` that begins the ctor-initializer, `None` when the definition has
  none (`S() {}`, WP-3200); `failed` when a mem-initializer failed its
  definition-time check (diagnosed; the instantiations then add no
  implicit initializers, [class.base.init]/9 is not applied after an
  error); the mem-initializers in written order.
- Every such constructor definition has a record, the empty list
  included (WP-3200): `S() {}` has `colon == None` and no
  mem-initializers, so a client tells "no ctor-initializer written" from
  a constructor that is no pattern (no record) on the `Ast` alone. The
  parser tells Sema which it is (`Sema::act_on_mem_initializers` takes
  `Option<Loc>`); `None` is never inferred from an empty list. The
  instantiation of the empty list is unchanged: the implicit
  initializers are added ([class.base.init]/9). The exception is an
  `INVALID` constructor definition: it gets a record only when a
  mem-initializer failed (`failed`, no list), as before. The cost is one
  cold-map entry with an empty list per pattern constructor: for
  `#include <bits/stdc++.h>` (libstdc++, `-std=c++26`) 1531 records, 108
  of them empty (1423 before), and the memory row `pattern_mem_inits`
  at 180 KB live of 43 MB.
- `PatternMemInit { id, loc, end, pack_expansion, init }`: `loc` is the
  first token of the mem-initializer-id (its qualifier included), `end`
  its last token (`)`, `}`, or the `...` of a pack expansion); the written
  range is `loc..=end`.
- `PatternMemInitId`: `Member(d)` for a non-static data member or an
  anonymous union's member (`Field` or `IndirectField`) of the class;
  `Type { ty, ident }` for a base or the class itself (a delegating
  constructor), `ty` as the definition resolved it: `B`, a dependent
  `Base<T>` (`TemplateSpecialization` of the parameter), the injected
  class `S<T>` for `S(..)` or `S<T>(..)`, a pack `Bs` for `Bs(a)...`,
  with `ident` the identifier when each instantiation looks it up again
  ([class.base.init]/2: `B(1)`, `S(0)`) and `None` when the type is
  bound at the definition (a qualified name, a template-id, `decltype`, a
  splice, a template parameter's name such as `T()` or `Bs(a)...`, or a
  typedef found outside a class with dependent bases); `Ident(s)` for an identifier the definition
  could not resolve (diagnosed, `failed` set; the instantiations skip it).
- `PatternMemInitArgs`: `Paren { args, lparen, rparen }` for `( list )`,
  the arguments' `ExprId`s (dependent ones as built at the definition);
  `List(e)` for a braced-init-list, `e` an `InitListExpr` of type `void`
  whose clauses are the written expressions, a nested braced list again
  such an `InitListExpr` and a designated clause `.q = 1` a
  `DesignatedInitExpr` (the same shape as any dependent braced list,
  §5.6). An instantiation substitutes these expressions; it never
  re-parses.

Why this shape: the record is the syntax a tooling client needs (which
entity each mem-initializer names, where, and with which expressions)
and nothing semantic, so it is the same for every instantiation and
survives a snapshot as plain data; a cold map keyed by the constructor
costs nothing for the constructors that are no patterns. The empty
list is a record too because a tooling client must see that the
definition writes no ctor-initializer without reading the source again
(the client request), and an absent record already means "no pattern".
A constructor
that is no pattern (a non-template class's non-template constructor, or
any instantiation) does not get a record: its resolved initializers,
implicit ones included, are `ColdDeclData::ctor_inits` (§2.4,
`Ast::ctor_inits`), as before. A failed constructor whose definition is
`INVALID` keeps no list.

Carriage: PCH snapshots carry the map with the `Ast` (§17; snapshot
format 166, 171 since `colon` is an `Option`). Module images carry the
record with the constructor, the empty one included, `colon: None` as
the location `NONE` (spec/modules.md §11; image version 89, 94 since
WP-3200): a `Member` by its name, looked
up again in the importing class; a braced list decomposed and rebuilt; an
image is refused (the source fallback) for a designated clause and for a
failed record.

The dump (§11) does not print the record. clang's dump of a pattern
constructor shows each `CXXCtorInitializer` with its argument list as a
`ParenListExpr 'NULL TYPE'` (or the written `InitListExpr 'void'`) only
where the member or an argument is dependent, and the initialization as
built at the definition otherwise (`v(1)` an `IntegerLiteral`, `c()` a
`CXXConstructExpr`, `w()` an `ImplicitValueInitExpr`); the record keeps
the written arguments only, so matching clang would need a second,
resolved list per pattern constructor.

Tests: `crates/kiln_parse/tests/pattern_mem_inits.rs` (every kind, a
failed and an unresolved one, the empty list of every kind of pattern
constructor, the record after a prefix snapshot round trip), `crates/kiln_driver/tests/front_end.rs`
(`pattern_mem_inits_through_a_module_image`).

### 8.7 Pattern syntax and the AST (WP-3027)
Sema side tables that hold parsed syntax of a pattern; each is either
reachable from the `Ast` or names the row that puts it there.

- the mem-initializers of a constructor in a template: reachable
  through `Ast::pattern_mem_inits` (§8.6).
- default member initializers of a class template's fields: reachable
  through the pattern field's `FieldData.init`.
- default arguments of a template's functions: reachable through the
  pattern parameter's `ParamData.default_arg`.
- a pattern's `noexcept(e)`: reachable through `ExcSpec::NoexceptExpr` on
  the pattern's function type (`ExcSpec::Deferred` names the pattern).
- requires-clauses: reachable through `TemplateParamList.requires` and
  `templates.trailing_requires`.
- both branches of a constexpr-if in a pattern: reachable through the
  pattern's `IfData`.
- `explicit(e)`: reachable through `ColdDeclData::explicit_expr`.
- dependent attribute arguments: reachable through `AttrNode` operands
  and the dependent type nodes.
- friends of a dependent class (the written name and template arguments,
  the special member and qualifier, the member friend of a dependent
  specialization, a method friend's dependent qualifier): their names as
  written references with WP-3008; the written qualifier, template
  arguments, the friend's own template-heads and trailing
  requires-clause in its `FriendForm` row (§23, WP-3164).
- the template-head of a partial specialization defined after its
  declaration: not yet, row WP-3120.
- the written placeholder of a structured binding declaration and of
  each declarator of a multi-declarator group in a pattern: not yet, row
  WP-3121.
- a template template parameter written without `class`/`typename`: not
  yet, row WP-3122.
- location-only tables (keyword, placeholder, `...` and attribute
  positions of pattern syntax whose tree is on the `Ast`): not yet, row
  WP-3123, only if a tooling client asks.

### 8.8 The using-shadows of an unresolved name (WP-3400)
An `UnresolvedLookupExpr` (§5: a dependent call's callee, a function
template-id, an overload set resolved at the call) holds the
declarations its lookup found, the targets: a using-declaration's
shadow is looked through ([namespace.udecl]/1), so `legacy::forward<T>`
after `namespace legacy { using std::forward; }` lists `std::forward`
itself. The node also keeps, per element, the declaration lookup
actually found when that is a using-shadow (clang's `FoundDecl` in
`UnresolvedLookupExpr::decls()`): a tooling client tells
`legacy::forward<T>` from `acme::forward<T>` (one entity, two shadows)
and from `std::forward<T>` (no shadow). The using-directive route is not
kept here (§18.7, §18.9.1 for the written-reference table's).

- **Storage** (design choice: a parallel cold list, not pairs).
  `templates.unresolved_found: ColdMap<ExprId, ListId>` (map name
  `unresolved_found`, memory row of that name): a list of `DeclId`s
  parallel to the node's declaration list, each the `UsingShadow` (or
  `ConstructorUsingShadow`) through which the element at that index was
  found, else the element itself. An entry exists only when at least one
  element was found through a shadow, so a node without shadows costs
  nothing: its header, its declaration list, their order and targets are
  what they were before WP-3400.
- **Written** by sema where a node is built from a lookup result
  (`lookup::Found::found`, parallel to `decls`): an unqualified or
  namespace-qualified function template name, an overload set
  (`build_overload_ref`), a widened function template-id
  (`widen_function_template_id_dn`), an assumed template-id
  ([temp.names]/3) and an operator-function-id template-id, and a
  dependent call's single callee (from the `DeclRefExpr`'s
  `found_decl`). `Ast::note_unresolved_found(e, found)` keeps an element
  only when it is a shadow of the same entity as the declaration at its
  index; it writes nothing for a node that is not an
  `UnresolvedLookupExpr`, a list of another length, no shadow, or a
  node that already has an entry.
- **Substitution** keeps it: a rebuilt node naming the declarations of
  its pattern (a namespace-scope dependent call, a qualified overload
  set, a generic lambda's body substituted still dependent) takes the
  pattern's shadows, element by element (by entity when the lengths
  differ); a shadow that is a member of a class template's pattern
  becomes the shadow the instantiated using-declaration introduced in
  the enclosing specialization (dropped if none). That map is structural:
  the specialization's shadow may be hidden there by a member of the
  specialization (`Ast::shadow_hider`, §4.2). A rebuilt overload set
  leaves out an element the pattern found through a shadow the
  specialization hides, since lookup in the specialization finds the
  hider, which the set has: in `template <class T> struct D : B { using
  B::m; static int m(T); int call(T t) { return m(t); } };`, `D<int>`'s
  `m(t)` lists `D<int>::m(int)` and `B::m(double)` through `D<int>`'s
  shadow, not `B::m(int)` (WP-3403; before, the call was ambiguous). So
  no found list names a hidden shadow. A node made by a new lookup at
  instantiation records that lookup's shadows.
- **Snapshots and images.** PCH snapshots carry the map (§17). Module
  images carry it per node (`COLD_SHADOWS`, spec/modules.md §11.11); the
  importer records it through `note_unresolved_found`, so the same
  checks apply.
- **Query** (total, for any expression of the `Ast`):
  `Ast::unresolved_shadow(e, i) -> Option<DeclId>`: the shadow of
  element `i` of `Ast::unresolved_decls(e)`. `None` when `e` is not an
  `UnresolvedLookupExpr`; when `i` is not an index of its declarations;
  when the element was not found through a using-declaration: declared
  in the scope searched, made visible by a using-directive, or not found
  by a lookup at all (a set kiln forms without one: a typo correction's
  candidates, a structured binding's `get`, a literal operator's
  templates, a splice, the two-phase recovery retry).
  `Ast::unresolved_found_pairs(e) -> impl Iterator<Item = (DeclId,
  Option<DeclId>)>`: every element with its shadow, in the node's order
  (unqualified: newest first, spec/sema-overload.md §2.1); empty when
  `e` is not an `UnresolvedLookupExpr`.

Tests: `crates/kiln_parse/tests/unresolved_found.rs` (qualified and
unqualified, an inline namespace, two shadows of one entity, a class
using-declaration and its instantiation, a generic lambda substituted,
totality, the PCH snapshot and module image round trips).

## 9. Constant values
### 9.1 `ConstStore` (`kiln_ast::consts`, WP-043)
All results of constant evaluation that the AST retains are **interned**
`ConstValueId`s: equal values (same type, same bits, same relocations,
same padding, same active union members) have the same id, so
template-argument equivalence ([temp.type]) and `ConstantExpr`
comparisons are id equality. The store is append-only; ids are never
invalidated.
```rust
// Logical view (borrowing; the freeze/thaw boundary, not the storage).
enum ConstValue<'a> { Scalar(Scalar<'a>), Aggregate(ByteImage<'a>) }
enum Scalar<'a> {                       // `ty` is the canonical, cv-unqualified type
    Int { ty, signed: bool, bits: IntBits<'a> },  // integral, enum, char; 1..=2^24-1 bits
    Bool { ty, value: bool },
    Float { ty, kind: FloatKind, bits: u128 },    // exact encoding (−0.0 ≠ +0.0, NaN payloads)
    Null { ty, kind: NullKind },                  // Pointer | MemberData | MemberFunction
    Pointer { ty, base: PtrBase, offset: u64,     // also references; byte offset
              designated: Option<QualType>,       // `void *`: the designated object's type
              past: bool,                         // one past the end of a subobject (WP-948)
              unions: UnionPath },                // union members entered off default (WP-2200)
    MemberPtr { ty, member: DeclId, kind: MemberKind, derived: bool, path: &'a [DeclId] },
    Reflection { ty, id: ReflectionId },          // std::meta::info (M6)
}
enum PtrBase { Decl(DeclId), Function(DeclId), Temporary(DeclId),
               StringLit { lit: StringLitId, origin: ExprId },
               Const(ConstValueId), TypeInfo(QualType),
               Label { label: DeclId, origin: ExprId }, Absolute,
               LabelDiff { plus: ExprId, minus: ExprId, size: u8 } }
enum FloatKind { Half, BFloat16, Single, Double, X87Extended, Quad }
struct ByteImage<'a> { ty: QualType, bytes: &'a [u8], relocs: &'a [Reloc],
                       padding: &'a [ByteRange], unions: &'a [UnionMember] }
struct Reloc { at: u32, value: ConstValueId }       // pointer-like subobject
struct ByteRange { start: u32, len: u32 }           // padding run
struct UnionMember { at: u32, field: DeclId }       // active member of the union at `at`
```
- **Types.** Every value carries its canonical, cv-unqualified type; the
  store does not canonicalize. The same bits with different types are
  different values.
- **Integers** are two's-complement `IntBits` (normalized `u64` words,
  bits above the width zero) plus `signed`. Widths up to 64 bits are inline.
  Wider ones (`__int128`, `_BitInt(N)` up to 2^24−1 bits) go to a word pool.
- **Floats** are the exact encoding in their format, zero-extended to
  `u128`. Bits above `kind.bits()` are `Malformed`. X87 is 80 bits with an
  explicit integer bit. PPC double-double is not supported.
- **Pointers** are `(base, byte offset)`, as in the Oven's memory model
  (spec/oven.md). Identity is `(type, base, offset, designated, past,
  unions)`. The designator path is not stored: printing, mangling and
  substitution recover it from the type and offset (§9.3), except for the
  members of unions it enters, which type and offset cannot tell apart
  (`union { int a; int b; } u`: `&u.a` and `&u.b`), below.
  - **Union paths** (WP-2200; [temp.type]/2.4: `&u.a` and `&u.b` are
    different template arguments, and clang's lvalue path mangles them
    `soiL_Z1uE_E` and `soiL_Z1uE_0E`). `unions` is an interned list of
    `FieldDecl`s (`UnionPath`, an id: `NONE` is 0 and the store keeps
    the lists in its `paths` pool, deduplicated, so equal lists have
    equal ids and the value stays `Copy` and is compared by id). Each
    entry is a member of a union the designator path from `base`'s
    object to the designated subobject (of the pointee type, or the
    `designated` type of a `void *`) enters, outermost first, and it is
    listed **only when it is not that union's default member**: the
    first non-bit-field member in declaration order whose bytes hold the
    position and that has a subobject of the pointee type there
    (`consts::union_default_member`, the one rule every reader applies
    where the list names no member of the union). The field also
    identifies its union, and a path crosses a union type at most once
    (no union contains itself), so a reader at a union takes the listed
    member of it, if any, else the default. This is the canonical form:
    a pointer to `u.a` is `NONE` however it was formed, and a pointer
    that crosses no union (the common case) is always `NONE` and costs
    nothing. `consts::canonical_union_path` (given a `PrintEnv`, the
    base object's type, the offset, the pointee and the members the
    pointer's designator names) computes it; the Oven calls it when it
    freezes a pointer whose register carries a union member designator
    (spec/oven.md "Union member designators"). A pointer without a
    pointee type (a `void *` with no `designated`) keeps `NONE`. A
    past-the-end pointer (`past`, or at the end of its complete object)
    lists the members of the object it is past (rule C4 below: `&t.u.a
    + 1` and `&t.u.b + 1` are different values, WP-3869).
  - **Designators** (WP-3869). The full designator of a pointer is
    **derived on demand**, never stored: `consts::designate` is the one
    walk from `(root type, offset, pointee, past, unions)` to a
    `Designator`, and printing (§9.3), mangling (spec/abi.md,
    `lvalue_path`), the union-path rules above (`canonical_union_path`,
    `union_members_entered`, `union_path_member`) and clients
    (`ConstStore::designator(value, env) -> Option<Designator>`) all
    consume it.
    ```rust
    struct Designator {
        root: PtrBase, root_ty: QualType, // the base object and its type
        steps: Vec<Step>,                 // outermost first
        past: bool,                       // one past the end of what `steps` designates
        object_ty: QualType,              // the designated object's type, cv accumulated
        natural: bool,                    // pointee type == object type (else a cast)
        offset: u64,                      // the value's offset: derived, not identity
    }
    enum Step { Base { class: DeclId, is_virtual: bool },
                Field { field: DeclId, union_index: Option<u32> },
                Index(u64), Opaque }
    ```
    The value keeps only the identity-bearing extras a `(base, offset)`
    pointer cannot recover, and only when it needs them: `past` (an
    interior past-the-end pointer) and `unions` (a union entered off its
    default member); every other pointer stores neither (`false`,
    `NONE`) and pays nothing, in the Oven or in the store.
    `designate` makes the canonical form:
    - **C1** One direct base per `Base` step, never flattened
      (`Shape::Record` lists direct bases first, then fields, then
      every virtual base at its complete-object offset).
    - **C2** A virtual base is one `Base { is_virtual: true }` step from
      the most-derived class of the enclosing complete object (the root,
      a member, an array element), however the source converted to it;
      a base subobject is never entered by its own virtual bases.
    - **C3** "Object + past": a past-the-end pointer designates the
      object it is past, plus `past`. `&s.a + 1` is `[Field a]` + past,
      `a + len` is `[.., Index(len - 1)]` + past (an `Index` never
      equals the length), `&x + 1` is `[]` + past. `past` is the stored
      bit or the offset being the complete object's size (whose
      past-ness the offset implies, so the value stores `false`). The
      object past is the one of the pointee type that ends at the
      offset: the walk below runs at `offset - sizeof(pointee)`.
    - **C4** Every union step carries `union_index` (its member's
      position among the union's fields), the default member included.
      The member is the one the union path names, if it holds the
      target there, else the union's default member.
    - **C5** For a `void *` with `designated`, the steps designate the
      object the conversion named (of type `designated`), and `natural`
      is false.
    - **C6** Members at one offset (an empty base, a
      `[[no_unique_address]]` member) are told apart by the target
      type: a class is entered by its first member, in `Shape::Record`
      order, that covers the position and holds a subobject of the
      target type there; the walk stops at the outermost subobject of
      the target type at offset 0.
    - **C7** The record is total: where no member, element or base holds
      the target (an incomplete type, a pointee without a size, a
      reinterpreted offset), the steps end in `Opaque`.
    Identity laws, for valid template arguments of one type:
    - **L1** These are equivalent: template-argument-equivalent
      ([temp.type]/2), equal `(root, steps, past)`, equal
      `ConstValueId`, equal kiln mangling.
    - **L2** The record never depends on which redeclaration was seen
      first (bases are first declarations) or how the argument was
      spelled (`&s.a + 1`, `s.a_arr + 1`, `(&s.a)[1]` meet in the Oven's
      `(base, offset, past)`).
    - **L3** The mangling is a function of the record: `so <type of the
      designated object> L <base> E [<offset>] <union-selector per
      union step> [p if past] E`, the plain `L <base> E` form when
      there are no steps and no past.
    The walk is linear in the depth of the designated subobject: each
    level chooses one member (no backtracking), and "holds a subobject
    of the target type" is memoized per `(type, position)` for the walk,
    so a type whose unions repeat one member type (`union { N a; N
    b; }`, nested 40 deep) costs depth times members.
    The Oven freezes a pointer into a union in this canonical form
    (`consts::canonical_union_pointer`, the cold path of a register
    that carries a union member designator). Its arithmetic steps
    within the members the designator names (spec/oven.md "Union
    member designators"), so `past` reaches the freeze intact; the freeze still
    re-derives it from the walk for a pointer the arithmetic gave
    without a designator. Past the end of an element another element
    follows, the pointer designates that element (C3); a pointer the
    walk at its offset cannot lead through the members its designator
    names, but the walk past the object before it can, is one past the
    end of that object (`&u.a + 1` beside `int b[2]`). A union path
    names members, not positions (`&q.b` and `&r.b` of two `union {
    int a; int b; }` members share one), so it is `past` that tells
    one past the end of `q.b` from `r.b` at the same address:
    arithmetic that took a sibling array's extent would lose it.
    A member pointer's `natural` (its own type: no base/derived path
    and the member's declared type as pointee) is derived the same way,
    `Ast::member_pointer_natural(value)`, not stored: it is a function
    of `(ty, member, path)`, so it never splits a value.
    `PrintEnv::size_of(ty)` (default `None`) gives the sizes C3 needs;
    `PrintEnv::write_pointer(value, out) -> bool` (default false) lets
    a client print a pointer-like value itself: the printer calls it
    for every pointer, top-level or inside an aggregate, and uses its
    text when it returns true.
  - `Function` bases carry offset 0 except in a C address constant
    (`(char *)f + 1`, C23 6.6p9, WP-1304).
  - A `LabelDiff` base is the difference of two label addresses as an
    integer, `&&plus - &&minus` plus `offset` (GNU C, clang's
    `AddrLabelDiff`; WP-1304): only a `Pointer` of integer type carries
    it, only a C static initializer's fold makes one, and its relocation
    is `size` bytes wide (1, 2, 4 or 8; code 8 + log2 `size`), the only
    relocation narrower than a pointer. Images (PCH, modules) refuse it,
    as `Absolute`.
  - A `Const(id)` base must already be in the store. It names a subobject
    of another frozen value (an object with static storage and no
    declaration of its own).
  - A `StringLit` base is the array object created by evaluating the
    `StringLiteral` expression `origin`; `lit` is its contents. Two
    pointers into equal literals from different expressions are different
    values, and comparing them is unspecified ([expr.const]/5.24). Neither
    id is validated (against the `StringPool` or the expression arena).
- **Member pointers** store the member's `DeclId` plus clang's
  member-pointer path and the derived flag. They do not store an offset,
  because union members share offsets and [temp.type] compares member
  identity.
- **Aggregates** (class, array, union, `_Complex`, vector) are a **byte
  image** in target layout. A constant expression's result is fully
  initialized ([expr.const]), so no init mask is stored. Images are
  little-endian and target-specific (one target per compilation).
  `push_aggregate` requires this canonical form and otherwise returns
  `ConstError::Malformed`:
  - **`bytes`:** the complete object, `sizeof(T)` bytes.
  - **`relocs`:** one entry for **every** pointer-like subobject, null
    included. Entries are sorted by `at`, non-overlapping and in bounds, and
    the image bytes they cover are zero. The value must be pointer-like. Its
    width is `reloc_width`:
    - pointer, null pointer, data-member pointer: one pointer;
    - member-function pointer, null or not: two pointers (Itanium);
    - reflection: 8 bytes.
  - **`padding`:** every byte that is not part of a value. That includes
    alignment and tail padding, the unused bytes of `long double`, and union
    bytes outside the active member (all of them when no member is active).
    Runs are sorted, non-empty, coalesced (never adjacent), in bounds,
    disjoint from relocations, and their bytes are zero. This is the
    "shadow summary".
  - **`unions`:** one entry per union subobject that has an active member,
    sorted by `(at, field)`. The `FieldDecl` also identifies the union, so
    nested unions at the same offset are unambiguous.
- **Freeze and thaw (the Oven's use).**
  - *Freeze* bottom-up:
    1. Intern each pointer-like subobject with `push_scalar`.
    2. Build the image, with zero bytes under relocations and padding.
    3. Call `push_aggregate`.
  - *Thaw*:
    1. `memcpy` `bytes(id)` into a new allocation.
    2. Walk `shadow(id)`. It yields maximal `Value`/`Padding` runs, plus
       one `Pointer(ConstValueId)` run per relocation, in order, covering
       the image exactly. Mark `Value` bytes initialized and `Padding`
       bytes uninitialized, and write the provenance of each `Pointer`.
    3. Set the active members from `unions(id)`.
  - No layout is re-derived. The store contains no Oven logic.
- **API.** `with_pointer_bytes(u8)`; `Default` is 8.
  - `Ast::new` uses `ConstStore::with_pointer_bytes` with
    `TargetTypes.pointer_bytes`.
  - Interning: `push_scalar`, `push_aggregate` and `push` return
    `Result<ConstValueId, ConstError>`. `lookup` finds an existing value
    without inserting.
  - Reading:
    - `get` returns the whole `ConstValue`; `ty` and `kind` return parts of
      it.
    - `scalar` and `aggregate` return `Option`.
    - `bytes`, `relocs`, `padding` and `unions` return the image tables
      (empty for scalars). `shadow` iterates the runs above.
    - `reloc_width`; `len` and `ids`.
    - `push_union_path(&[DeclId]) -> Result<UnionPath, ConstError>`
      interns a union path (the empty list is `UnionPath::NONE`);
      `union_path(UnionPath) -> &[DeclId]` reads one.
  - `ConstError` is either `Capacity` (an id space or a 4 GiB pool is full;
    a fatal diagnostic) or `Malformed` (a canonical-form violation; an
    internal error in the caller).
- **Storage.** Each value has a 16-byte node (`NODE_BYTES`) holding the
  type, a tag word with the kind, flags and a 24-bit extra field, and two
  payload words. Per-value costs:

  | value | bytes |
  |---|---|
  | int ≤ 64 bits, bool, float ≤ 64 bits, null, reflection | 16 |
  | wider int | 16 + 8 per word |
  | x87 or quad float | 16 + 16 |
  | pointer | 16 (+8 if the offset is ≥ 2^32; +16 for a designated type; +16 for a union path, whose list costs 8 + 4 per entry once per distinct list) |
  | member pointer | 16 + 4 per path entry |
  | aggregate | 16 + 24 (pool starts and cached 64-bit hash) + `sizeof(T)` + 8 per relocation, padding run and union entry |

  - Every value also costs about 5 bytes of intern table. The table is a
    hashbrown `HashTable<ConstValueId>` keyed by FxHash. It stores ids
    only; keys are re-read from the pools.
  - An aggregate's hash is cached, so growing the table never rehashes
    images.
  - Pools are `u32`-indexed: 4 GiB of image bytes in total.
  - A pointer with a union path sets bit 4 of the node's extra field
    (its base code is bits 0-3) and keeps its offset in the word pool,
    followed by the base's second id, the designated type and the
    `UnionPath`, each when present. Union path `i + 1` is the span
    `upaths[i]` of the `paths` pool; an index rebuilt from the pool
    (also after a snapshot restore) deduplicates them.
  - `HeapSize` reports these rows: `nodes`, `words`, `paths`, `aggs`,
    `bytes`, `relocs`, `padding`, `unions`, `upaths`, `intern`.
  - `content_bytes() -> u64` is the interned content: the length of every
    pool times its element size (the rows above except `intern`, without
    spare capacity). It is deterministic on every 64-bit host and does not
    change when a value already present is pushed again, so its difference
    across a freeze is what the freeze added. The Oven reports that
    difference as `frozen_bytes` (spec/oven.md, R-OVEN-2): freezing an
    aggregate equal to one already frozen yields the same `ConstValueId`
    and adds 0 bytes (`crates/kiln_ast/tests/consts.rs`,
    `crates/kiln_oven/tests/nested.rs`).
- **`StringPool`** (`kiln_ast::strings`, also WP-043).
  - `intern(StringEncoding, code_units: &[u8]) -> StringLitId` dedups by
    `(encoding, bytes)`. The code units are little-endian, `unit_bytes()`
    each, and exclude the terminating null. `try_intern` reports errors
    instead.
  - `get(id) -> (StringEncoding, &[u8])`, `unit(id, i)`, `unit_count`,
    `object_bytes` (`(units + 1) × unit size`), `write_literal`.
  - `StringEncoding` is `Ordinary`, `Utf8`, `Utf16`, `Utf32`, `Wide16` or
    `Wide32`.
  - Dedup is **storage only**. Equal ids do not make two literal
    evaluations the same object ([lex.string]), so the Oven must not fold
    `"a" == "a"` from ids.
- **Deviations from the original sketch, and open questions**
  - **Node size and pools.** A node is 16 bytes, not 12. Values have no
    `BlobId` or `ListId`: images, words and paths live in the store's own
    pools. `BlobId` is unused.
  - **Pointers.** Bases gained `Function` and `Const`; `Decl` is
    variables and template parameter objects only. Pointers store no
    `path` but the non-default union members on it (`unions`, WP-2200). The offset is unsigned: a pointer before its base is never a
    constant.
  - **Nulls and member pointers.** `NullPtr` became `Null { kind }` so that
    the image width is known. Member pointers carry `kind`.
  - **Shadow summary.** Only padding is stored. `Value` and `Pointer` runs
    are derived.
  - **Pointer identity.** A `void *` keeps the type of the object it
    designates (`designated`, set by the Oven's freeze from its void tag;
    `None` for every other pointer), and it is part of the value's
    identity: `(void*)&s` and `(void*)&s.x` (same type, base and offset)
    are different values, as [temp.type]/2.4 and clang's lvalue path keep
    them apart, and mangle differently (`cv <type> ad ...`). `past`
    (WP-948) marks a pointer one past the end of a subobject that does
    not end its complete object (`&s.a + 1`, `arr[0] + 2` in a 2x2
    array): its offset is that of the next member or element, which it
    must not reach through ([expr.add]/4, footnote; clang's lvalue path
    keeps the subobject). It is canonically `false` at or past the end of
    the complete object and for every pointer into it, so it is set only
    when it changes what the pointer may access (store flag `F_PAST`). Together with
    the offset it names the subobject. A template argument pointing to
    the first element of an array variable is re-keyed to the array
    (`Sema::undecayed_void_ptr_arg`): clang ignores that decay.
    Pointers of different types (`&arr` vs `&arr[0]`) were already
    distinct.
  - **Bit-fields.** The store keeps no bit-level padding inside a
    bit-field storage unit (unnamed bit-fields, unused high bits): those
    bits are stored as zero. No constant evaluation reads them: the Oven
    bit-casts a bit-field object member by member and skips unnamed
    bit-fields (`kiln_oven/src/vm/bitcast.rs`), so they stay
    indeterminate, as [bit.cast]/2 says
    (`bit.cast/constexpr-bit-field-padding-of-constant.cpp`).
  - **Byte order.** Every kiln target (aarch64 and x86-64 Linux) is
    little-endian; the image is laid out for that.

### 9.2 Where values are cached
| cache | content |
|---|---|
| `ConstantExpr.b` | value of a constant expression (§5.5) |
| `VarData.eval` | `NotEvaluated → Evaluating → Value(id) / NotConstant`; `Evaluating` detects self-reference; used for `constexpr`/`constinit` vars, `const` integral vars usable in constant expressions, and static-storage constant initialization (codegen emits the value); when it is written: below |
| `EnumConstant` payload | value (`Int`) |
| `TemplateArg::Value` | the converted non-type argument (spec/types.md §8.3) |
| `TemplateParamObject` | the object's value |
| `IfStmt` | `if constexpr` via its `ConstantExpr`; `if consteval` needs no value |
| `Annotation` attr | annotation value (M6) |

**When `VarData.eval` is written** (WP-2504). Every constant
initializer sema checks is evaluated when it is checked, and the
result is written then, once: `Value(id)` or `NotConstant`. The checks
are a `constexpr` (or `constexpr` structured binding's) initializer
(`check_constexpr_init`), an in-class initializer of a non-inline
`const` integral or enumeration static data member
(`check_in_class_static_init`: `struct S { static const int x = 1; };`),
and a `const` non-volatile integral or enumeration variable with static
storage (`fix_const_int_init`: a namespace-scope one, an out-of-line
static data member definition, `const int S::y = 2;`). The check runs
where the initializer is: at the declaration, or, for a member of a
class template specialization or a variable template specialization,
when the initializer is instantiated (at its first use, at the end of
the translation unit, or by an evaluation session's on-demand read). So
the two forms of a `const` static data member agree: each has its value
from its check (before WP-2504 the in-class form was evaluated by its
check but the value dropped). A dependent initializer (a template's
pattern) is not evaluated and stays `NotEvaluated`. A later use never
writes `eval` (except, with `-fkiln-static-init-facts`, the end-of-unit
pass of §25.2): an Oven that reads a variable still `NotEvaluated` (one
no check covers: a non-`const` one read by a lax fold, an initializer
not yet instantiated) evaluates its initializer into its own global
object, which that Oven keeps, and leaves `eval` as it is. A module or
precompiled header image carries `eval` as written
(`crates/kiln_parse/tests/eval_session_results.rs`
`evaluated_values_are_written_when_checked`).

### 9.3 Printing values
`ConstStore::print(id, &StringPool, &dyn PrintEnv, &PrintOptions, &mut
String)` (or `display(..) -> String`). The store knows bytes, not types,
so it reads type information through `PrintEnv`, whose methods all have
context-free defaults (`NoEnv`):
- `shape(ty) -> Shape` gives the layout facts the printer needs:
  - `Int { width, signed, style }` (value bits; `_BitInt(N)` reads N bits
    and its remaining object bits are padding), `Bool`, `Float(kind)`;
  - `Pointer { pointee, reference }`, `MemberPointer`, `Reflection`,
    `NullPtr`;
  - `Array { elem, stride, len }`;
  - `Vector { elem, stride, len, bit_packed }` (fixed-length GNU/clang
    vectors, WP-3896; `bit_packed` is true for 1-bit-per-lane `bool` ext
    vectors; vector byte sizes share `TargetTypes::vector_width_align_bits`
    with `kiln_abi::layout`, WP-3915; integer lanes print in plain decimal
    without casts or char quotes, matching clang's `APValue::printPretty`);
  - `Record { members, union }`, with each `Member` carrying name, type,
    bit offset, size, bit-field width and `FieldDecl`, bases first;
  - `Unknown`.
- Names: `decl_name` (default `#d17`), `decl_type`, `type_name` (default
  `#t5`), `enumerator`, `reflection` (default `^^#r3`).
- `size_of(ty)` (default `None`; C3 of §9.1 "Designators") and
  `write_pointer(value, out) -> bool` (default false: the printer's own
  spelling).
- A pointer's designator is `consts::designate`'s (§9.1
  "Designators"): it enters each union by the member its union path
  names, else by the union's default member, and other records by the
  first member holding the pointee.

`PrintOptions { style, max_depth: 10, max_elems: 32, include_type: true,
enum_cast: false }` are the defaults (`PrintOptions::DEFAULT`).

`ConstStore::print_exact(..) -> bool` prints the same text and answers
whether it is exact: false when some part printed as a placeholder (an
`Unknown` shape's `{...}` or `?`, an undecodable subobject's `?`, a
`max_depth` `{...}` or `max_elems` `...` truncation, a `Const` base's
`#c12`, a `Temporary` or label base, an offset no designator recovers
(`+off`), an infinity or NaN). `display_string_of` of a value uses it
(spec/reflection.md §3.9, WP-564).

**Dump** (`PrintStyle::Dump`, the `value=` fields):
- **Integers:** decimal at any width (`-5`, `18446744073709551615`).
  Characters and enums are numbers too.
- **`bool`:** `true` or `false`.
- **Floats:** the shortest round-trip form in Rust `{:e}` notation, for
  every `FloatKind`: `1.5e0`, `1e-1`, `-0e0`, `inf`, `-inf`, `nan`.
  A `FloatingLiteral` in a printed expression (a `static_assert`
  requirement, a template argument) is clang's `PrintFloatingLiteral`
  instead: `APFloat::toString` with round-trip precision
  (`consts::fltstr::to_string(kind, bits, 0)`: `1`, `0.10000000000000001`,
  `2.5E+10`), a `.` after a bare integer, then the suffix of its type
  (`F` `float`, `L` `long double`, `F16` `_Float16`, `Q` `__float128`;
  none for `double` and `__fp16`): `1.`, `2.F`, `2.99999992E-5F` (WP-410).
- **Null values of any kind:** `nullptr`.
- **Pointers** print as `&name` plus a designator:
  - The designator is `consts::designate`'s (§9.1 "Designators") from
    the base's type (`decl_type`, or the `Const` value's type), printed
    as clang's `APValue::printPretty`: an `Index` step `[i]`, a `Field`
    step `.f`, a `Base` step nothing, except that every field after a
    base step names the last such base (`&d.B::x`, `&vd.VB::v`). A
    past-the-end pointer whose last step is `Index(i)` prints `[i + 1]`
    (`&arr[2]`, `&ua.b[2]`), any other ` + 1` (`&s.a + 1`, `&t.u.b +
    1`, `&x + 1`, `&d + 1` for `static_cast<B *>(&d) + 1`; WP-3869).
  - The walk stops when the offset is 0 and the type equals the pointee:
    `&arr` vs `&arr[0]`, `&s.in.y`, `&arr[3]`. The types are compared
    ignoring top-level cv, including the cv of array elements
    (`PrintEnv::same_unqualified`, clang `hasSameUnqualifiedType`), so a
    `const int (*)[2][2]` to the `int[2][2]` member of a const object
    prints `&fake.c`, not `&fake.c[0][0]` (WP-792).
  - If no designator can be recovered (an `Opaque` step), the pointer
    prints as `&name+off`.
  - String literals print as `"hi"` at offset 0, otherwise `&"hi"[1]`
    (index in code units, with the `u8`/`u`/`U`/`L` prefix).
  - Other bases: `&f` (function), `&#c12.a` (a `Const` base),
    `&typeid(T)`.
  - References print like pointers.
- **Member pointers:** `&` followed by `decl_name(member)`.
- **Reflections:** `env.reflection`.
- **Aggregates:** `{1, 2, {3}}`.
  - Bases are nested braces. Unnamed bit-fields are skipped, and named
    bit-fields are decoded at bit offsets.
  - A union with a named active member prints `{.x = 1}`; with an
    unnamed active member (an anonymous struct or union member), it prints
    `{.<anon N> = ...}` where `N` is the active member's 0-based index in
    the record's field list (`U{.<anon 0> = {1, 0}}`,
    `U{.<anon 1> = {1, 0}}`, nested
    `U2{.<anon 0> = {.<anon 1> = {1}}}`, WP-3884 — clang's own
    `.U::(anonymous struct at F:L:C) = ...` embeds paths and collides for
    macro-expanded anonymous members). Unnamed bit-fields are counted in
    that 0-based field-list index (`[class.bit]/2` notes they are not
    members; counting them keeps every field's index distinct). With no
    active member, `{}`.
  - An aggregate deeper than `max_depth` prints as `{...}`. After
    `max_elems` elements the list ends with `, ...`.
  - An aggregate of `Unknown` shape prints as `{...}`, and an undecodable
    subobject as `?`.

**Template arguments** (`PrintStyle::TemplateArg`), after clang's
`TemplateArgument::print`:
- **Integers** follow the type's `IntStyle`:
  - `Plain { suffix }` gives `5U`, `5L`, `5UL`, `5LL`, `5ULL` (no suffix
    for `int`).
  - `Cast` gives `(short)5`.
  - `Char(enc)` gives `'a'` or `u8'a'`, and `SmallChar` (`signed char`,
    `unsigned char`) gives `(signed char)'a'` when the type is included,
    spelled as clang's `CharacterLiteral::print` (WP-437): the simple
    escapes `\\ \' \a \b \f \n \r \t \v`, printable ASCII verbatim,
    otherwise `\xhh` below 256 (`'\x00'`, `'\xc8'`), `\uhhhh` up to
    `0xffff` and `\Uhhhhhhhh` above, lowercase and zero-padded (an
    ordinary `char` is masked to its byte). The expression printer
    (`CharacterLiteral` in a static-assertion requirement or a dependent
    argument) uses the same spelling; string literals keep §2's.
  - `Enum` gives the enumerator, fully qualified by its scope (clang
    `printQualifiedName`; an unscoped enumeration adds no component:
    `n::E::X`, `n::ub`), or `(n::E)7` when no enumerator matches. A
    cast prints the canonical type with every name scoped
    (`PrintEnv::arg_type_name`; `A<(n::E)5>` for `(n::EE)5`). Sema's
    `TypeNames::write_value` uses this style for every integer, so
    diagnostics print `S<n::E::b>` and `Ch<'x'>`, not `S<1>` and
    `Ch<120>` (WP-303). An enumeration whose underlying type is `bool`
    has the `Enum` style too (a one-byte unsigned integer shape, not
    `Bool`), and its enumerators' `bool` values match: `X<B::Nay>`,
    `[V = B::Nay]` in `__PRETTY_FUNCTION__`, not `1` (WP-683).
  - With `enum_cast` (and no `include_type`), an enumeration value no
    enumerator matches still prints as its cast (`(n::E)7`, not `7`), so
    the spelling re-parses as the enumeration (`display_string_of`).
- **References** print without `&` (`x`).
- **Class values** print as `S{1, 2}`: only the value's own class is
  named, a member or base subobject is a braced list as in the dump
  (`Out{{2}, 1}`, `D{{1}, 2}`; clang's `APValue::printPretty`). The GCC
  form (`gcc`) names every class (`Out{In{2}, 1}`).
- **Floats** print by default as clang's `APValue::printPretty`
  (`GetApproxValue`): rounded to `double` (to nearest, ties to even) in
  C's `%e` form with six digits after the point, a signed exponent of at
  least two digits, and no suffix (`1.000000e+00`, `-0.000000e+00`,
  `1.234568e+08`), `INF` / `-INF`, `nan` (`consts::format_float_clang`;
  WP-1414), used for diagnostics, constant-evaluation notes, AST and
  vtable dumps, DWARF debug information, and `__PRETTY_FUNCTION__`.
  With `exact_floats` (enabled for entity keys via
  `AstNames::for_keys`, written-reference dumps, declaration-extent
  dumps, and function-name dump labels/sort keys, WP-3883), floats print
  losslessly (`consts::format_float_exact`):
  finite values (including `-0e0` vs `0e0` and subnormals) use the
  shortest round-trip decimal in `{:e}` notation (`format_float`) followed
  by the type's suffix (`""` for `double`, `f` for `float`, `L` for
  `long double`, `f16` for `_Float16`, `fp16` for `__fp16`, `bf16` for
  `__bf16`, `Q` for `__float128`, `f128` for `_Float128`,
  `f32`/`f64`/`f32x`/`f64x` for the extended types); infinities print
  `inf` / `-inf` and NaNs distinguish sign, quiet vs signaling, and
  payload (`nan`, `-nan`, `nan(0x1)`, `snan(0x...)`, or x87
  `nan(raw:0x...)` for clear integer bit), prefixed with `(<type>)` for
  non-`double` types (`(float)inf`, `(float)nan`). On x86_64, x87 80-bit
  `long double` encodings canonicalize like LLVM `APFloat` when entering
  constant evaluation (`consts::canonicalize_float_bits`):
  pseudo-denormals (`exp == 0`, integer bit set) become canonical normals
  (`exp == 1`) and unnormals (`exp` in `1..0x7fff`, integer bit clear)
  become `exp == 0x7fff` NaNs (matching pseudo-infinity / pseudo-NaN), so
  distinct template arguments never print alike. A pointer or reference
  to a `TemplateParamObject` prints its class-type value (`&F{1e-1}`)
  under `exact_floats`, and clang's `&<template param F{1.000000e-01}>`
  in default clang form.
  `gcc_float` keeps GCC's form (spec/reflection.md §3.9).
- Everything else prints as in the dump.
- The type (suffix or cast) shows only where clang's `IncludeType` asks
  for it: in a type's argument list, an argument of a template parameter
  that is a non-type parameter with a placeholder type (`auto`, a class
  template placeholder; `Ast::nttp_has_deduced_type`, clang
  `shouldIncludeTypeForArgument`): `D<5UL>` for `template <auto N>`, `A<5>`
  for `template <unsigned long N>`. The type printer learns the template
  from the specialization or template-id (`write_arg_list_of`,
  `TypeNames::arg_includes_type` / `write_value_typed`). An argument kept
  as an expression prints as written, with its integer-literal suffix
  (`D<7ul>` written prints `D<7UL>`; WP-292). A function template
  specialization named in a diagnostic (`'f<2U>' has been explicitly
  marked deleted here`, `'d<9ULL>' is deprecated`) prints every one of its
  own arguments typed: clang's `FunctionDecl::getNameForDiagnostic` passes
  no parameter list, so `shouldIncludeTypeForArgument` is true
  (`SemaNames::typed_args_of`; a nested template-id keeps the rule above;
  test `temp.param/function-spec-name-typed-args.cpp`, WP-366). The same
  holds for the "in instantiation of function template specialization"
  note and the explicit-instantiation diagnostics (`'f<2UL>'`,
  `'C<4>::m<5U>'`; `Sema::fn_spec_decl_name`); a variable template
  specialization prints them bare (`'v<2>'`; test
  `temp.param/instantiation-note-typed-args.cpp`, WP-1844).

**String escapes** (`StringPool::write_literal`):
- `\\ \" \n \t \r \0 \a \b \f \v` print as escapes.
- Printable ASCII prints verbatim.
- Every other code unit prints as `\x{hh}` (lowercase hex).

## 10. Reflection and injection (M6)
Specified in **`spec/reflection.md`**: `ReflectionTable` and the
`Reflectee` variants (§2.2), identity and alias sugar (§2.3), and
`define_aggregate`'s injected `Field`s, which are the one exception to
§2.4's "frozen at `}`" (§6.2). Splice nodes are covered in §5.
Each variant's key, the `^^` operand mapping, template arguments,
printing and the consteval-only rules as implemented are in
**`spec/reflection-repr.md`**.

## 11. The AST dump format
Specified in **`spec/ast-dump.md`** (split out to keep both files
readable): the text format, driver options, the normative M2 node lines
with a clang-verified example, the template/lambda sketch, the clang
normalizer for differential tests and the harness `expect: ast` outcome.
The dump prints this AST as is: one line per node, children in the order
of §4–§6, every type, value category, cast kind and cached value visible.

## 12. Agent parallelization
The AST is the hub; the plan front-loads the pieces that let everything
downstream start *without the parser*. Ids (§2.1) and the `Ast` field
skeleton land first as a ~1-hour stub commit; after that the WPs below
proceed in parallel. Each WP's acceptance is a set of tests named here.

| WP | scope | interface consumed → produced | acceptance |
|---|---|---|---|
| A ast-core | ids, arenas, `IdLists`, `DeclName`, decl/expr/stmt headers + M2 payloads, lookup tables, redecl table, `MemReport`, **`AstBuilder`** (typed constructors computing dependence, used by sema, tests and the loader) | §2–§7 → `Ast`, `AstBuilder` | size asserts; builder unit tests; lookup/redecl tests |
| B types | `TypeContext`, interning, canonical types, M2 kinds, `TypePrinter` | spec/types.md | types.md §14 |
| C const-store | `ConstStore`, interning, value printing | §9 → `ConstValueId` | round-trip + printing tests |
| D dump | dump printer, options, filter | ast-dump.md, A+B+C → text | ast-dump.md §4 golden via `AstBuilder` |
| E dump-loader | text → `Ast` for the M2 subset (inverse of D; types re-parsed by a small declarator parser) | ast-dump.md → `Ast` | `load(dump(ast))` round-trips on all goldens |
| F clang-normalizer | `xtask clang-ast` | clang JSON → ast-dump.md text | M2 sample matches ast-dump.md §4 byte for byte |
| G harness | `expect: ast` outcome | ast-dump.md §7 | harness self-tests |
| H parser-M2 | declarations, declarators, expressions, statements → sema actions | lexer/pp → `AstBuilder` | M2 conformance tests (dump goldens) |
| I sema-conv | implicit conversion sequences → `ImplicitCastExpr` chains, usual arithmetic conversions, integral promotions, literal typing ([lex.icon] table) | `AstBuilder`, types | dump goldens per [conv]/[expr.arith.conv] paragraph |
| J abi-layout | `TargetTypes`, `record_layout` | spec/types.md §11 | layouts vs clang `-fdump-record-layouts` |
| K oven-compile | AST → KBC compiler for the M2 subset | `Ast` (from E's loader at first), `SemaBridge` (§13 Q2) | spec/oven.md tests, fed by loaded dumps |
| L codegen-M2 | AST → LLVM IR | `Ast` from E | IR/run tests on loaded dumps |

E is the multiplier: once it exists, K and L test on hand-written or
clang-normalized dumps (F) while H and I are still being built, and a
parser bug cannot block Oven or codegen progress. B and C are leaf work
with no dependency on each other. Conflict surface: A owns
`crates/kiln_ast/src/{ids,decl,expr,stmt}.rs`, B owns `types/`, C owns
`consts.rs`, D/E own `dump/`; `lib.rs` re-exports are the only shared
file.

## 13. Open questions (each with a recommendation)
1. **Type-layer questions** — `hashbrown` (types.md T1), kiln_ast →
   kiln_lex for `Symbol` (T2), `SubstTemplateTypeParm` sugar (T3),
   kiln_sema → kiln_abi (T4), TypeLoc deferral (T5), `InjectedClassName`
   canonical form (T6). Recommendations are in spec/types.md §16.
2. **Oven / sema borrow conflict.** spec/oven.md has `Oven::new(ast: &Ast,
   bridge: &mut dyn SemaBridge)`, but the bridge (sema) must *mutate* the
   Ast while the Oven runs (instantiating a body on `function_body`,
   `define_aggregate`, interning `ConstValue`s), which Rust rejects while
   `&Ast` is held. *Recommend* amending oven.md: the Oven holds no `&Ast`;
   `SemaBridge` gains `fn ast(&self) -> &Ast`, `fn ensure_body(&mut self,
   f: DeclId) -> Option<StmtId>`, `fn ensure_layout(&mut self, r: DeclId)
   -> &RecordLayout`, `fn consts(&mut self) -> &mut ConstStore`; the Oven
   re-borrows `bridge.ast()` per compile step and keeps only ids (valid
   forever by §2.4). Bonus: `Oven` loses its lifetime and can live for the
   whole TU, keeping its KBC and fold caches across evaluations.
3. **Dump uses clang's class names and glyphs.** *Recommend* yes: the
   clang oracle (ast-dump.md §6) and contributors' clang familiarity
   outweigh the freedom to rename; deviations are listed in ast-dump.md §4.
4. **Dump loader (WP E).** *Recommend* yes, M2 subset only, growing on
   demand; it is test infrastructure, not a product feature.
5. **Harness `expect: ast`.** *Recommend* yes (ast-dump.md §7).
6. **Instantiated bodies retained** (append-only arenas, §2.4). A heavy
   constexpr/template TU keeps every instantiation. *Recommend* accept
   for M2–M6 and measure in M7; the escape hatch is a per-function
   "body arena" that can be dropped after codegen, which the id design
   allows without changing node types.
7. **Semantic-only `InitListExpr`** (§5.6). *Recommend* yes. Designator
   diagnostics are emitted while the list is checked; template patterns
   keep the written form (§5.6).
8. **Single-threaded sema per TU.** *Recommend* yes; parallelism is across
   TUs and inside the Oven's own budgeted evaluation, not inside sema.
9. **TU-local ids and modules.** *Recommend* defer: M4 imports re-intern
   through constructors (types.md §10); id-range remapping only if the
   M7 profile demands it.
10. **`static_assert` message type.** clang 19 prints its type as `NULL
    TYPE`; kiln marks it `unevaluated`. *Recommend* keep the deviation
    (normalizer rewrites clang's form).

## 14. Tests (`crates/kiln_ast/tests/`)
- `layout.rs`: `size_of::<ExprNode>() == 20`, `StmtNode == 16`,
  `DeclNode == 28`, `FunctionData == 24`, `VarData == 24`, `AttrNode == 16`,
  `Option<ExprId> == 4`, and the types.md list.
- `builder.rs`: dependence propagation per expression kind; value
  categories of the M2 kinds; redeclaration groups; lookup for overload
  sets, transparent contexts and inline namespaces; P2169 `_` multiple
  declarations.
- `consts.rs`: interning identity (`-0.0` vs `+0.0`, union active member,
  pointer relocations), printing per §9.3.
- `dump/`: the ast-dump.md §4 example (built by `AstBuilder`) equals the
  golden; each M2 line form of ast-dump.md §3 has a focused golden; with
  `ids,locs`; filter mode; no trailing whitespace anywhere.
- `loader.rs` (WP E): `dump(load(text)) == text` for every golden.

## 15. Supervisor decisions (2026-10-28, binding)
Q1 see types.md §17. Q2 **approved**: spec/oven.md is amended (§"Interface")
so the Oven holds no `&Ast`; it lives for the whole TU and reaches the AST
through `SemaBridge::ast()`/`ensure_body`/`ensure_layout`/`consts()`.
Q3 yes (clang class names/glyphs). Q4 yes (dump loader, M2 subset, test
infrastructure). Q5 yes (`expect: ast`). Q6 accepted; `Ast::memory()` must
report instantiation-retained bytes as its own row from day one so M7 can
see it. Q7 yes. Q8 yes. Q9 defer. Q10 keep.
Work packages A–L (§12) are the M2 plan; ids in docs/BACKLOG.md are
WP-041..052 in that order.

## 16. Implementation refinements (WP-041, normative)
These refine or replace the text above where they differ; each says why.
1. **`Symbol`/`Interner` live in `kiln_source::symbol`** (and `FxHasher` in
   `kiln_source::fx`), not `kiln_lex`: `kiln_ast` must name symbols without
   depending on the lexer. `Ast::new(symbols: Arc<Interner>, types:
   TypeContext)`; `Ast::symbols()` borrows the interner.
2. **`DeclName` identifier payload = `Symbol` index + 1** (29 bits), so the
   all-zero `DeclName` is `DeclName::EMPTY` (§3). Non-identifier names
   (operators, conversion functions, constructors, destructors, deduction
   guides, literal operators) intern their extra data in **`Ast.names:
   NameTable`**, a field added to §2.2.
3. **Id exhaustion panics** (`"<Id> id space exhausted"`): 2^32 nodes is
   far beyond any memory budget, and the oven's budget (§9, oven.md) stops
   runaway evaluation long before; a diagnostic path would cost every push.
   Index 0 is a dummy in every arena so `Option<Id>` is 4 bytes.
4. **`ListId::EMPTY` = index 1** is the shared empty list; payloads default
   to it instead of `Option<ListId>`.
5. **`lookup_local(ctx, name) -> LookupResult`** (`None | One(DeclId) |
   Many(&[u32])`, with `single`, `len`, `to_vec`, `iter_with_inline`)
   instead of `&[DeclId]`: the single-decl case (≈95%) stores no set.
   Overload sets are `Vec<Vec<u32>>` (no `smallvec`, per the no-new-deps
   rule); the high bit of each raw entry is `via_inline`.
6. **Lookup placement.** `ctx` is first mapped through `redecl_context`
   (skips `LinkageSpec`/`Export`) and `primary_context` (namespace → first
   declaration; class/enum → its definition, else itself). Beside them,
   `Ast::enclosing_namespace(d) -> DeclId` (WP-3924) walks semantic
   contexts (`DeclNode::ctx`) from `d` through classes, functions,
   enumerations, `LinkageSpec`, `Export`, and any other non-namespace
   declaration to the innermost enclosing `Namespace` or `TranslationUnit`
   (itself included when `d` is already one), with `primary_context`
   applied so reopened namespaces return their first declaration and
   `TranslationUnit` (`self.tu`) counts as the global namespace. Inline
   namespaces are not skipped (an inline namespace returns itself, and its
   members return that inline namespace). Following semantic contexts
   means a `DeclKind::Friend` node yields its befriending class's
   enclosing namespace, while the befriended declaration (`Function`,
   `CXXRecord`, …) yields its own semantic enclosing namespace (the
   befriending class's namespace for an unqualified hidden friend; the
   nominated namespace for a qualified cross-namespace friend such as
   `friend void M::g();`). Only TU,
   Namespace, CXXRecord, ClassTemplate(Partial)Specialization and Enum own
   tables; a decl in any other context (function, block) gets no table
   entry and is not appended to a member list. Unscoped enumerators are
   also entered in the enclosing context; inline-namespace members are
   entered in each enclosing namespace up the inline chain with
   `via_inline`; `add_inline_child` is called on the first inline
   declaration. A redeclaration replaces its predecessor in place (order
   preserved); a P2169 `_` declaration (`DeclMisc::name_independent`) is
   always appended. Friend declarations are entered; sema filters by
   `misc.friend`.
7. **Begin locations** of declarations whose begin ≠ `loc` and the
   **end locations** of `CallExpr`/`UnaryExprOrTypeTraitExpr` (`rparen`)
   live in cold `ColdMap`s (`DeclArena::begin_loc`, `ExprArena` cold
   `end_loc`): they are rarely read and would grow the hot header.
8. **`IndirectField`**: its payload is the `ListId` chain of fields (from
   the anonymous member to the named field), read with
   `Ast::indirect_field_chain`; the decl is `IMPLICIT`.
9. **Base specifiers** are stored in `DeclArena::base_specs` (a vector of
   `BaseSpec`); `RecordData::bases` lists 1-based indices into it.
10. **`ParamData`** = `{default_arg, original_ty, index: u16, flags:
    u16}`. Parameters are created after their function (their `ctx` is the
    function), so `FunctionData::params` is attached once afterwards with
    `AstBuilder::set_params` (write-once while the list is `EMPTY`).
    `set_params` also records the function's minimum argument count
    ([dcl.fct.default]; clang's `getMinRequiredArguments`: the counted
    parameters up to the last without a default argument or a
    `DEFAULT_ARG_PENDING` flag, a pack never counted) in a side vector
    parallel to the function payloads, one byte each (`DeclArena::min_args`;
    WP-663). The byte reads "unknown" (`None`) for more than 254 counted
    parameters and once a parameter of the set list gains a default
    (`set_default_arg`/`mark_default_arg_pending` on a parameter that had
    none), until `Ast::refresh_min_args` re-records it; a caller counts
    then. Whether the byte is known never changes a result. The side
    vector is a memory-report row (`decls.min_args`) but is left out of
    the node meter (`Ast::node_live_bytes`), so the instantiation report's
    bytes do not change with it.
    The high byte of `flags` (`ParamData::SCOPE_DEPTH_MASK`) is the
    parameter's function-scope depth, the number of prototype scopes
    enclosing its own (clang's `getFunctionScopeDepth`; `scope_depth()`,
    `scope_depth_flags(depth)`; WP-305, used by the `fL` mangling and the
    canonical profile of a parameter reference, spec/abi.md §8.15).
11. **`DeclRefExpr`/`MemberExpr` `aux` = `NonOdrUse`** ([basic.def.odr]/5
    classification, filled by sema).
12. **String literals:** `AstBuilder::string_literal` takes an already
    interned `StringLitId` (`StringPool::intern(encoding, code_units)`,
    owned by WP-043), keeping the builder free of encoding logic.
13. **Enums:** `AstBuilder::enumeration(h, flags, fixed: Option<(underlying,
    promotion)>, prev)` sets the types at declaration for a fixed
    underlying type; otherwise `complete_enum_definition(e, computed)`
    supplies them (and errors if they were fixed already).
14. **Instantiation meter (§15 Q6):** `begin_instantiation` /
    `end_instantiation` nest; only the outermost pair adds the growth of
    node bytes (decls, exprs, stmts, attrs, lists, lookup, redecls) to the
    total. `memory()` always has the row `instantiation.retained` (count =
    instantiations, live = reserved = retained bytes); it overlaps the
    arena rows, so `MemReport::live_bytes` excludes rows starting with
    `total`/`instantiation`. It also has the rows `journal.lookup`,
    `journal.decl_types` and `journal.redecls` (WP-661): the redeclaration
    index's change journals (spec/sema.md), which the node meter does not
    count.
15. **Potentially-constant variables** ([expr.const]/3) are approximated in
    dependence propagation as "const-qualified or `constexpr`" (no
    integral/enumeration type check): over-approximating value dependence
    is safe (it only defers evaluation to instantiation).

**Landed (WP-140): GNU asm nodes.** `GCCAsmStmt`'s side record is
`AsmData` (`StmtArena::asm_data`): template literal and location, a slice
of the operand table (`asm_operands(s)`: `AsmOperand { name, constraint,
constraint_loc, expr }`, outputs then inputs), clobbers and labels
(`ListId`s), the closing `)`, and `srclocs` (a raw `u32` list of clang's
`!srcloc` values, filled by sema); `aux` holds `asm_bits`
(`VOLATILE`, `GOTO`, `INLINE`, `BASIC`). Built with
`AstBuilder::gcc_asm_stmt(data, ops, bits, loc)`. A namespace-scope
asm-declaration is `DeclKind::FileScopeAsm` (`AstBuilder::file_scope_asm`,
`Ast::file_scope_asm_string`). For `asm goto` (`asm_bits::GOTO`), `labels`
holds the `LabelDecl`s named in the label operand list (each recorded as a
`RefRole::Label` written reference, §18.4).

**Landed (WP-140): `PredefinedExpr`.** `__func__`, `__FUNCTION__`,
`__PRETTY_FUNCTION__` ([dcl.fct.def.general]/8; clang `PredefinedExpr`):
`aux` is the `PredefinedKind` (`Func`, `Function`, `PrettyFunction`;
`Exprs::predefined_kind`), `a` the `StringLiteral` holding the name
(`Exprs::predefined_name`, its only child). An lvalue of `const char[N]`;
in a dependent context it has type `QualType::DEPENDENT` and no child.
Built by `AstBuilder::predefined_expr(kind, ty, name, func, loc)`.

**The function it names (WP-2823).** `b` is the function the name is
computed from, `Option<DeclId>` (`ExprArena::predefined_function`, role
`Opt(Decl)` in §20), so a tooling client finds it without searching by
extents. It is the innermost enclosing function of the expression's
context, as clang's `getPredefinedExprDecl` finds it
(`Sema::enclosing_function`), and always recorded (one word the node
already had, no table):

| written in | `predefined_function` | the name (clang 19 and 22, `-ast-dump`) |
|---|---|---|
| a function body, a constructor's member initializer, a coroutine | that function (the constructor, the coroutine) | `f`, `C::C()`, `co` |
| a lambda body | the closure's call operator (a generic lambda: its pattern, then each specialization) | `operator()` |
| a template pattern (a function template, a member of a class template) | the pattern's function; the node is type-dependent with no literal | none until instantiation |
| an instantiation | the specialization: instantiation rebuilds the node in the specialization (`TransformPredefinedExpr`) | `t`, `f` |
| namespace scope, a default argument, a default member initializer, a template head's requires-clause | `None`; `-Wpredefined-identifier-outside-function` (clang names the translation unit) | `""`, `top level` for `__PRETTY_FUNCTION__` |

clang's other contexts (a block, a captured statement, an Objective-C
method) do not exist in kiln. The module image carries the word (an
optional context declaration, `IMAGE_VERSION` 87) and the PCH snapshot
carries it as the node's word (`FORMAT_VERSION` 161, the roles row
changed). Tests: `crates/kiln_parse/tests/predefined.rs`, one case per
row.
`ExprArena::mark_instantiation_dependent(e)` sets
`ExprDeps::INSTANTIATION` on a `SourceLocExpr` or `CXXDefaultArgExpr`
whose function name changes per specialization (sema, §5.8).
`ExprArena::mark_type_dependent(e)` sets `ExprDeps::TYPE_VALUE_INST` on
a `DeclRefExpr` to a variable captured by copy in a lambda whose
explicit object parameter has a dependent type ([temp.dep.expr]/3;
sema-lambda.md §4.4).

## 17. Snapshots (WP-1380)

`Ast` is a `kiln_snap` root (spec/snap.md "Hand-written roots"); the
encoding is not called by the compiler yet. `crates/kiln_ast/src/ast/snap.rs`,
`types/snap.rs`, `consts/snap.rs` and `strings.rs` hold the hand-written
impls and their classification tables; every other table derives `Snap`.

- **State** (written as data): every arena and side table of
  `DeclArena`, `ExprArena`, `StmtArena`, `AttrArena`, `AnnotArena`,
  `IdLists`; the type context's node, canonical, side and name arenas,
  argument lists and expression profiles; the constant pools; the string
  bytes and entries; names, lookup sets, redeclarations, templates,
  reflections, modules, contract sites, the instantiation meter, the
  journals; the declaration-extent table with its on bit (§19.6); the
  shared `Arc<Interner>`. Hash maps are written as entries.
  **Every cache is state**: record layouts, class virtuals, vtable
  layouts and comparison categories are recomputable, but `-fdump-ast`
  prints cached layouts only and the categories record a check already
  diagnosed, so dropping them is observable.
- **Rebuilt** on read: the type context's intern tables (types,
  template names, nested-name-specifiers, argument lists, profiles) from
  the arenas plus the list of ids that were never interned (reserved
  nodes, VLA types), inserted in id order; the constant store's intern
  table; the string pool's table; the operator lookup sets' content
  index (§8.5, lazily, at the next intern). A later intern of existing content
  returns the old id, and new content gets the id it would have got in
  the original.
- **Transient**: `TypeContext.profile_scratch` (reset); `written_refs`
  is not part of the `Ast` encoding: since stage 5 (WP-1934) `Sema`'s
  root writes it as a section of its own right after the AST, and the
  restoring compilation's own option decides whether that section is
  read or skipped (§18.10.1). Within the table, the scratch of one
  declaration or instantiation (`inst_target`, `spec_pending`,
  `spec_last`, `spec_watch`, `spec_key`, empty at rest) is transient, its two
  indexes (`adl_index`, `spec_seen`) are rebuilt, and its `on` bit is
  the restoring compilation's.
- **Validated** on read (an `Invalid` error, never a panic): arena
  lengths agree (dummies present, `functions`/`min_args` paired), every
  node's payload or side index is inside the table it indexes, type
  lists and canonical links are in range, node kinds are known, every
  constant decodes and passes the interning checks, string entries lie
  in the byte pool, a record's base list and a cast's base path name
  base-specifiers in range. **Typed ids** (WP-1396): every id type of
  `ids.rs` decodes by hand, rejecting an index above its `MAX_INDEX` (and
  a `QualType` with type index 0) and recording the largest index read
  per id space (`ids::space`, `Reader::note_id`); the decoded AST checks
  each space's maximum against the arena it indexes (`Ast::check_ids`),
  and `Sema`'s restore checks again after the Oven and its own fields
  (which hold ids into the AST) are decoded. `MAX_INDEX` itself, the
  filler of the arenas' dummy entries, is not recorded. Not covered:
  ids packed into untyped `u32` slots (`ExprNode`/`StmtNode` operands
  other than cast paths, `IdLists` values other than base lists), which
  need a per-kind walk, and `DmsId` (it indexes the Oven's table).
- **Links out of the AST**: `Loc`, `Span` and `FileId` into the
  `SourceManager` (a separate root, which must be in the same snapshot);
  `Reflectee::DataMemberSpec(DmsId)` into the Oven's `DmsTable` (the
  `ReflectionTable.dms` copy exists only after codegen's `set_dms`);
  builtin ids in the cold decl maps into the compiled-in builtin tables
  (same binary only); the journals' readers are sema's side indexes.

Tests: `crates/kiln_driver/src/snap_tests.rs` (round trips of the
`bench/pch` prefixes and a GCC 16 `<meta>` prefix, corruption), and
`largest_records_are_fixed_size` in `types/snap.rs`.

## 18. The written-reference table (WP-1930)

An opt-in side table of the names written in the source, each with the
declaration it denotes. It serves tooling clients (cross-referencers,
renamers, include checkers) that need "what does this spelling name" for
every written name, without re-resolving. `kiln_ast::written_refs`; the
field `Ast::written_refs`. Built in stages:

| stage | content | row |
|---|---|---|
| 1 | the table, its iterators and dump; expression names, member names, nested-name-specifier components before them, with the `qualifier` chain | WP-1930 |
| 2 | type names in every type-specifier context, template names, base specifiers, member-initializer ids | WP-1931 |
| 3 | declarative contexts: using-declarations and -directives, namespace alias targets, declarator-id qualifiers and the names they redeclare, elaborated and friend references, specialization targets, concept names, designators, deduction-guide names; their lookup provenance; the identifier-accounting test (§18.8) | WP-1932, WP-2100, WP-2131 |
| 4 | per-specialization entries for dependent names, in a separate table keyed by (pattern entry, specialization) (§18.9) | WP-1933 |
| 5 | carriage in PCH snapshots and module images | WP-1934 |
| | the join with expressions; the leading `::` and the `~` (§18.11) | WP-2326 |
| | the found set of a dependent entry: what lookup found at the template definition (§18.12) | WP-2472 |
| 6 | operator uses and user-defined-literal suffixes outside dependent contexts: roles `operator` and `ud-suffix`, flags `REWRITTEN` and `REVERSED`, the closing token of `[]` and `()` (§18.13) | WP-2820 |
| 6b | dependent operators, folds, their found sets and per-specialization rows, `SPEC_BUILTIN` rows, dependent `(` (§18.13.6) | WP-2910 |
| 6c | `new`, `delete` and `co_await` entries, dependent ones with their rows (§18.13.6) | WP-2911 |
| | lookup-time marks: per row the declaration count when its lookup ran, a block-directive bit, per-specialization ADL marks, and the unit's using-directive index (§18.17) | WP-3918 |

### 18.1 Contract

- **Opt-in.** `WrittenRefs::is_on()` is false unless the front end's
  `ParseOptions::written_refs` is set (the driver's
  `-fkiln-written-refs` and `-fkiln-dump-written-refs` set it, and the
  front-end library entry's `FrontEndOptions::written_refs`, WP-2320,
  spec/driver.md "Front-end library entry"). Off,
  every recording site costs one predictable branch on that flag and
  allocates nothing; the table is empty, `Ast::memory()` has no row for
  it, and a snapshot or image differs from a compiler without the table
  in its format version and one empty-section marker only (§18.10.4).
- **One entry per written name.** A name is recorded once where the
  parser consumed it, however many times lookup ran on it, when the
  expression it names is built: after the names in its own template
  argument list, before those of a following call's arguments; a
  qualifier's components come before the name they qualify. Clients that need source order sort by `range`. Names are recorded from parser call sites, never from the
  sema actions they call (those also run for implicit names and during
  instantiation), except where noted in §18.4.
- **Read access**: `iter()` (all entries, with their `WrittenRefId`),
  `get(id)`, `len()`, `enclosed_by(d)` (the entries whose `enclosing` is
  `d`), `dump(ast, sm, main)` (§18.6). Entries are never removed after
  the parse except by `truncate` (§18.5).

### 18.2 The entry (28 bytes, a `size_of` unit test)

| field | type | meaning |
|---|---|---|
| `range` | `Span` (8) | the name as written: `lo` the start of its first token, `hi` the end of its last token, as kiln token locations (macro provenance intact, §18.5). The name only: `a::b::f` is three entries. An operator-function-id (`operator==`, `operator""_x`, `operator new[]`) is one entry over all its tokens; a destructor name `~T` has the range of `T`; an operator use is its operator token (`[` or `(` of a subscript or call, the closing token in the leads, §18.11.2) and a ud-suffix the suffix within its literal token (§18.13) |
| `entity` | `Option<DeclId>` (4) | the declaration the name denotes after resolution: for an overloaded name, the function overload resolution selected (a function template specialization when it selected one); through a using-shadow, the underlying declaration. `None` for a dependent name in a template pattern and for a name whose resolution failed (flags tell which) |
| `found` | `Option<DeclId>` (4) | what lookup found when it differs from `entity`: the using-shadow (`found_decl` of the reference), or the function or variable template whose specialization `entity` is. Member accesses found through a member using-declaration record the using-shadow in `found` across every form (WP-3731): implicit `this` (`m`, `g()`, `mt<int>()`), explicit `this->m`, `o.m` / `p->m` / `(&o)->m`, qualified `D::m` / `o.D::m` / `p->D::m`, pointer-to-member `&D::m` / `&D::g` / `&D::h` / `&D::mt<int>` (inside and outside the class, including overloaded member functions), static members, member templates (function, static function, variable, class, alias), nested types and enumerators, anonymous-union `IndirectField`s, overloaded member calls (the selected candidate's shadow when the base overload wins, none when the derived class's own overload wins), and dependent/template `SpecRef` and `SubstRef` rows (including dependent bases `using Base<T>::m;` and `using typename Base<T>::Ty;`); direct inheritance without a using-declaration leaves `found` empty |
| `enclosing` | `Option<DeclId>` (4) | the innermost declaration whose source extent contains the name's first token (§18.3); `None` only when the table was filled without a TU |
| `qualifier` | `RefQualifier` (4) | for a name written after `::`: the entry of the component immediately to its left, `GLOBAL` for a leading `::`, or `SPECIFIER` after a `decltype(...)::` or splice specifier, which has no entry (§18.11.2, WP-2828); `NONE` for an unqualified name |
| `role` | `RefRole` (1) | the syntactic role (§18.4) |
| `flags` | `u8` (1) | `DEPENDENT` (a dependent name in a template pattern: no entity until instantiation), `UNRESOLVED` (lookup or overload resolution failed), `MEMBER` (a member or member template name written after `.` or `->`, §18.7), `REWRITTEN` (8: an operator entry whose function a rewritten comparison candidate selected, [over.match.oper]/3.4), `REVERSED` (16: the reversed synthesized candidate, always with `REWRITTEN`) (§18.13.3), `GROUP` (32: a name of a decl-specifier-seq a declarator group shares, §18.3.1), `INEXACT` (128: the name is not one run of source text in one location space; the range is its first token, §18.2.1) |
| `how` | `RefLookup` (1) | how lookup found the name (§18.7, WP-2130) |
| `extra_flags` | `u8` (1) | `REF_WOULD_BE_DEPENDENT` (1, `WrittenRef::would_be_dependent()`, dumped `would-be-dep`, WP-3933): a template-pattern expression or member-initializer (`mem-init`) entry that resolved at definition time (`DEPENDENT` is not set and `entity` is `Some(_)`) whose specialization may still bind to a different entity or specialization — a member of the current instantiation (`this->m`, implicit `m`, `R::m`, `C<T>::m`, constructor member initializer `A() : m(...)`, [temp.dep.type]/1, [temp.dep.expr]/5), a member of a current-instantiation base accessed through the current instantiation, a member of a templated local class ([temp.pre]/8), or a name inside a member template or generic lambda inside a template that depends on an enclosing template's parameters (never a member template's own parameters). `REF_PACK_INDEX_QUALIFIER` (2) identifies a pack named by a pack-index qualifier (§18.4). `REF_DEPENDENT_TYPE_MEMBER` (4) classifies deferred member lookup through a dependent type qualifier (§18.9.1). Uses the remaining alignment byte so the entry stays 28 bytes |

**Failed lookup and dependence (WP-2291).** `UNRESOLVED` and
`DEPENDENT` never both hold, and an entry with an entity is never
`UNRESOLVED` (one that is also `DEPENDENT` prints `dep`, §18.6). Which
of the two an entry without an entity has:

- **Outside a template**, a name that names nothing is `UNRESOLVED`
  (`(unresolved)`): an undeclared identifier, a member name after `.` or
  `->` whose object expression is invalid or not of class type, a call
  no candidate fits, a name in an expression sema could not form (a
  template-id whose template argument is invalid). kiln builds a
  recovery expression for such a name, type-dependent like clang's
  `RecoveryExpr` (its type is unknown); that dependence is error
  recovery, not a dependent name, and the table reads the recovery
  expression as a failure, never as `DEPENDENT`.
- **In a template pattern**, a dependent name ([temp.dep.general]: a
  type- or value-dependent id-expression, a member of a dependent
  object expression or of an unknown specialization, a component of a
  dependent nested-name-specifier and the name after it, a dependent
  type name) is `DEPENDENT`, and so is the callee of an unqualified call
  with a dependent argument even when ordinary lookup found nothing
  (argument-dependent lookup at instantiation may find it,
  [temp.dep.candidate]). A non-dependent name is looked up and bound at
  the definition ([temp.res.general]); when that fails it is
  `UNRESOLVED`, exactly as outside a template, and clang diagnoses it at
  the definition too: an undeclared identifier, a member name after an
  invalid object expression, a name in an expression sema could not form
  (also when the name itself is dependent, `T::template f<undeclared>`:
  the expression is ill-formed in every specialization), and the callee
  of a call with no dependent argument whose overload resolution fails
  at the definition. Such a callee is recorded before its call's
  arguments are parsed, as `DEPENDENT` until they tell, and becomes
  `UNRESOLVED` when the call is resolved at the definition and fails
  (`written_call_failed`).

A `DEPENDENT` entry with a definition-context lookup also has a found
set, the declarations that lookup found, in a side table (§18.12); the
entry itself does not change.

No padding bytes remain (`extra_flags` takes the final byte, keeping
28 bytes). Deviation from a 4-byte `entity`-only design:
`found` and `qualifier` are stored, not derived, because deriving `found`
needs the expression (not kept for nested-name-specifier components) and
deriving the chain needs range arithmetic over tokens.

`RefQualifier` is a `u32`: 0 none, `u32::MAX` global, otherwise a
`WrittenRefId` index + 1. A qualifier entry always precedes the entry it
qualifies. The tokens of a name outside its `range`, the leading `::`
of a globally qualified name and the `~` of a destructor name, are in a
cold side table (§18.11.2); the location an expression stores for a
name is `name_lo(id)` (§18.11.1).

#### 18.2.1 The range contract (WP-3866)

Every entry's `range` is a half-open range `[lo, hi)` with `lo < hi`
in **one location space**: both ends are in the same file range (the
buffer's own range or one inclusion of it, spec/source.md "Types") or
in the same macro expansion entry, so `same_entry_distance(lo, hi)` is
`Some` and is the name's length in bytes. `hi` is the end of the name's
last token, the location just past its last byte, in that same space
(an entry is `[base, base + len]` with one extra position precisely so
that it holds that end). The source manager's mapping is monotone on
such a range: `spelling_loc(lo)` and `spelling_loc(hi)` are file
locations of one file range exactly `hi - lo` apart. So a tooling
client's path

```
let sp = Span::new(sm.spelling_loc(e.range.lo), sm.spelling_loc(e.range.hi));
sm.editable_file_range(sp)   // Some((file, begin, end)), begin < end
```

gives the bytes of the name where it is spelled (in a `#define` for a
name from a macro body, in the argument for one from a macro argument,
in the header for one in an included file), and is never `None` for an
entry: the spelling of a range is one file range, which rule 1 of
spec/source.md "Editable file ranges" maps to itself. (`editable_range`
of the raw `range` is a different question, what editing the name's
*use* edits, and is `None` for a name inside a macro body, as spec/source.md
documents.)

A range is measured from the token the parser consumed; where the
parser no longer holds the token, sema re-reads the text from the
token's start (`Sema::token_end`, which hands a name with a `\u`, `\U` or `\N{...}`
universal-character-name or a line splice to the lexer's own
`kiln_lex::token_end`, so `caf\u00e9` and `a\` newline `b` are measured
whole, `written_refs/ucn-splice.cpp`) and maps the end back with
`SourceManager::loc_in_range_of(start, offset)`, never
`SourceManager::loc(file, offset)`, which is the buffer's own range:
for a name in an included header that put `hi` before `lo` (a
specialization target, an explicit instantiation's, a deduction
guide's or constructor's declarator-id; a tooling client dropped 156
references of LLVM's `lib/Support` over it).

A name whose tokens come from different spaces is mapped into one when
it is recorded (`SourceManager::one_space_range`, spec/source.md
"Ranges in one location space"): an operator-function-id or
conversion-function-id whose `operator` a macro spells while the
operator or type after it is written in the file (`R{}.OP==(r)`,
`&R::OP==`, `OP int()` with `#define OP operator`) spans from the
invocation `OP` to the end of its last token, the file range a reader
sees; a name entirely inside one macro body or argument keeps its macro
locations. The mapping is exact: it never takes in text of a token the
name does not have.

A name whose tokens are not one run of source text in one space, so no
range covers exactly its text, is recorded **inexact**: its range is
the name's first token (still a valid range under the contract) and
its flags carry `REF_INEXACT` (dumped `inexact`, §18.6). Sema checks
every name with the last 32 tokens the parser consumed
(`RecentTokens`, fed by `Parser::bump` while the table is on), where
it finds the name's tokens by its ends. The name is exact only when
all of these hold, and inexact otherwise (it fails closed):

- **All its tokens are kept.** A name of more than one token that is
  no longer all in the window (longer than 32 tokens, `operator
  decltype(1+1+...)`, or recorded after 32 more were consumed) is
  inexact whatever its text; one token is exact.
- **Each gap is blank.** Between two neighbouring tokens,
  `SourceManager::gap_range` (spec/source.md "Ranges in one location
  space") must find one space holding both, in order, and the text
  there must be whitespace, comments or line splices. So an `#include`
  between two tokens (`decltype(` before a header that spells `1`),
  a directive between them (`#define`, `#undef`, `#pragma`), text a
  macro body puts between them (`R{}.VA(x)(r)` with
  `#define VA(...) __VA_OPT__(operator) ==`: `operator) ==`), tokens
  from two arguments of one invocation (`R{}.P(operator, ==)(r)` with
  `#define P(a, b) a b`, whose invocation spells the comma, or
  `Q(==, operator)` with the arguments in the other order, at any
  level of nesting: `#define P(a, b) I(a) b`; two invocations,
  `I(operator) I(==)`, are fine), text an empty macro expansion leaves
  between a token
  and the edge of its argument (`R{}.W(operator EF(junk)) ==(r)` with
  `#define EF(x)`, or an empty object-like macro there) and a token
  pasted from two arguments (`CAT(oper, ator)==`) each make the name
  inexact. Blanks there are fine (`W( operator /**/) ==`).
- **The name maps into one space.** `one_space_range` must give a
  range: `operator` before an `#include` whose header spells `==`, and
  `W(R{}.OP) == r` with `#define W(x) x` (where the invocation also
  spells `R{}.`), are inexact, and so is a name whose first token
  begins a macro argument after an empty expansion
  (`R{}.W(EF(junk) operator) ==(r)`), or whose last token ends one
  before such an expansion: the mapping checks both edges the same
  way, and an argument other than the first (start) or last (end) of
  its invocation fails it too: stepping out of the macro takes in the
  other arguments' text (`R{}.W(SEL(junk, operator)) ==(r)` with
  `#define SEL(a, b) b`). The check reads forwards, so a `(` in a
  comment (`W(EF(junk) // (` with `operator) ==` on the next line) is
  not taken for the invocation's. A token of the name that a
  function-like macro's body spells makes the mapping take in the
  whole invocation, so the invocation's arguments must be blank too,
  apart from an argument the name's first token begins or its last
  ends: `R{}.OPN(junk) ==(r)` with `#define OPN(z) operator`,
  `R{}.operator EQF(junk)(r)` with `#define EQF(z) ==`, and an
  invocation whose parentheses hold a directive are inexact, while
  `R{}.OPN() ==(r)` and `C{}.OPF(int)()` with
  `#define OPF(t) operator t` map to the invocation.
  The mapping also fails, and the name is inexact, when its first and
  last tokens come from two arguments of one invocation with a token of
  the macro body between them (`C{}.PK(operator, int)()` with
  `#define PK(a, b) a const b`), and when it would be a range of a macro
  body that covers a parameter (`M2(R{}, ==)(r)` with
  `#define M2(o, x) o.operator x`: the body spells `o.operator x`,
  which every use of `M2` shares, and editing it would edit the
  definition, not this name). A name whose tokens a macro body spells
  entirely keeps its body range: there the body's text is the name.

A tooling client that rewrites names skips an inexact entry
or handles it by hand; it never edits text that is not the name. The
mapping happens before the check, so the check still holds every
recorded entry to the contract. The expression keeps its
own location (the macro location of `operator`), so such an entry
records it as `RefLead::expr` (`WrittenRefs::expr_lo`) and `name_lo`
returns it: the join (§18.11.1) is unchanged.

The check: `kiln_ast::written_refs::range_fault(sm, range)` returns
the first broken rule (`Invalid`, `NotOrdered`, `Empty`,
`SpellingNotOrdered`, `NotEditable`: the client path above gave
nothing, an inverted range or one splitting a UTF-8 character).
`Sema::push_written_ref` debug-asserts that a new entry is valid and
ordered. At the end of the unit (`ParseOptions::verify_written_refs`)
every entry is checked and each fault is the error
`drv_verify_written_refs`: always with `-fkiln-dump-written-refs`, so
every `written-refs:` test checks its ranges, and for any compile under
`KILN_VERIFY_WRITTEN_REFS=1`, which turns the table on
(`KILN_VERIFY_WRITTEN_REFS=1 cargo xtask test tests/conformance`, or
`libcxx --gate m3`: every compile inherits the variable). The variable
also turns the table on for a PCH producer, so `written_refs/pch-off.cpp`,
whose premise is a producer without the table, differs under it; no
other test changes. The lane over `tests/conformance` found one other
fault, fixed with it: `Sema::token_end` measured an identifier of
non-ASCII characters (a designator `ことば`) as one byte, splitting a
UTF-8 character. A non-ASCII character is now measured whole and
continues an identifier unless it is Unicode whitespace
(`kiln_lex::is_unicode_whitespace`, the lexer's own rule: a no-break
space after a name is whitespace, not part of it), and `$` continues
one (`written_refs/utf8-names.cpp`, `written_refs/unicode-whitespace.cpp`).
Review found the operator-name case above
(`written_refs/operator-from-macro.cpp`). The libc++ M3 gate (642
tests) is clean under it.

### 18.3 `enclosing`

Stored, not derived from ranges. **The rule**: a name is held by the
innermost declaration whose text contains it — the particular
redeclaration (a reopened namespace, the definition of a function, the
class being defined). A name inside a declaration (its type, its
initializer or value, its default argument, its declarator-id
qualifier, its attributes) is held by the declaration being declared,
whether that declaration has a name or not; a name in no declaration
is held by the lexical context (the namespace, class or function whose
body holds it). The holder is what a tooling client takes as "what an
edit of this name changes": the unit to check again. The cases
(WP-3143 completed the rule for the last five):

| declaration | holds the names of |
|---|---|
| a declarator of a simple declaration or a member declaration (a variable, a function declaration, a field, a `typedef` name) | its declarator and initializer, bit-field width or `= 0`; the decl-specifier-seq when it is the group's first (§18.3.1) |
| a function definition | its decl-specifiers, declarator and body (outside the declarations nested in it); for a lambda, its call operator holds its template-head (template parameter types, type-constraints, defaults, template-head requires-clause), exception-specification, trailing return type, trailing requires-clause and body (captures stay with the enclosing declaration per §18.4, and parameters hold their own types and default arguments; WP-3718) |
| a function parameter | its type and default argument (also late-parsed): so in `typedef void F(S);` the unnamed parameter holds `S`, as in a function declaration. For a friend declaration whose declarator creates no function declaration of its own (a friend function template specialization, deduced member template specialization, special member friend, or `[temp.friend]/5` member friend) and for any nested prototype parameter of a qualified friend declarator, sema adopts the prototype `ParmVar` onto the `Friend` declaration (or the befriending class on error recovery) rather than leaving it owned by a non-enclosing qualifier scope (WP-4018) |
| a field with a default member initializer | the initializer, also late-parsed |
| a concept definition | its constraint-expression |
| an alias-declaration (an alias template's pattern) | its type-id |
| an enumerator | its attributes and its value |
| a `static_assert` | its condition and message: the `StaticAssert` declaration (a `DeclId` without a name; the dump prints `static_assert@<line>:<col>` of its keyword) |
| a template | its template-head (each template parameter's type and default argument, the requires-clause): held by the templated declaration, the same declaration that holds the rest of the template's names (a function template's function, a class template's class, an alias template's alias, a variable template's variable); where no template owns the head's parameter list (a class or variable template partial specialization, an out-of-line member of a class template), the declaration the head's declaration declared; an enclosing head (`template<class T> template<class U>`) is held by the same declaration |
| stage 3: a using-declarator, a namespace alias, a tag declared by a class-, enum- or elaborated-type-specifier | its qualifier and name (the target of an alias); a tag its class-head-name and qualifier, an explicit or partial class specialization's template name |
| a using-directive (WP-3901) | its qualifier and the nominated namespace's name: its `nns` and `using-directive` entries, at namespace and block scope and when a macro writes it; the `UsingDirective` declaration (a `DeclId` without a name; the dump prints `using-directive@<line>:<col>` of its `using`) |

Not holders: a template parameter (its names are the template's: an
edit of them changes the template's signature, and the parameter is no
unit of its own), a requires-expression's parameter scope (its names
are held by the context around it), a friend's tag names (held by the
class granting friendship) and an explicit instantiation of a function or variable (it
declares nothing; its names are held by the context its qualifier
enters).

Mechanism: an entry is recorded with sema's current lexical context
(`Sema::ctx`: the namespace, class or function whose body is being
parsed). A declaration whose names are parsed before its `DeclId`
exists claims them: the parser takes `Ast::written_ref_mark()` (entry
count, decl count) at the declaration's start and calls
`claim_written_refs(mark, d)` once `d` exists (after the declarator,
again after the initializer). A claim sets `enclosing = d` on entries
after the mark whose current `enclosing` was created before the mark,
so a declaration nested inside (a lambda, a local class, a parameter)
keeps its own entries: the innermost claim wins. The declarators of
stage 1 also claim their `redecl`, `spec-target` and `elaborated`
entries. An explicit class instantiation's specialization claims its
qualifier and name, including later occurrences that reuse the
specialization. A template head's mark is taken at `template`; when the
templated declaration is parsed, `claim_template_head(mark, parsed)`
gives the head's remaining entries to the templated declaration (the
pattern of the template whose parameter list the head is, else
`parsed`, the last declaration the head's simple-declaration declared).
An enumerator, a `static_assert` and a using-directive (its mark taken
before its qualifier, WP-3901) claim with `claim_written_names`, names
only: their closures keep the lexical context (§5.9). A using-directive
whose operand is a splice (`using namespace [:^^a::n:];`) records no
`using-directive` entry, and the names in the splice's operand keep the
lexical context; one whose namespace name is not found (diagnosed)
makes no declaration, so its entries keep the lexical context too. The same
marks and claims decide closure owners otherwise (§5.9, WP-2023):
every other claim also claims the closures created since its mark,
and template parameters claim closures (not names).

#### 18.3.1 Declarator groups (WP-3144)

In `S a, b;` the decl-specifier-seq is written once and belongs to each
declarator ([dcl.decl.general]/3: each init-declarator is as if it were
in a declaration by itself), so a rename of `S` changes `b` too. The
one entry of `S` is held by the group's first declaration (`enclosing
= a`, as every reader has always seen it) and has the flag `REF_GROUP`
(32); the group's declarations, in order, are in a cold side table
keyed by the first: `group(first) -> Option<&[DeclId]>`, `holders(id)
-> &[DeclId]` (the group for a `REF_GROUP` entry, else `enclosing`
alone), `groups()` (every group, by first declaration). Which entries
are shared: those recorded in the decl-specifier-seq and the leading
attributes (before the first declarator) that the first declaration
holds after its claim. A name in a class or enumeration the specifier
defines, or in a lambda in it, keeps its innermost holder and is not
shared. A group has a row only when an entry is shared; a declarator
whose declaration failed is not in it. The cases: a member declarator
list (`struct C { S a, b; };`, `C::a` and `C::b`), a `typedef` list
(`typedef S T1, T2;`), a function and a variable (`S f(), v;`: `f` and
`v`); a structured binding declaration is one declaration whose
bindings are no declarator group (no flag); a group of one has no flag
and no row. Set by `Sema::act_on_end_group`, from the entry range the
parser gives `group_after_specifiers` after the decl-specifier-seq
(`WrittenRefs::share_group`); a truncation drops the rows whose first
declaration was made after its mark.

Rationale: `enclosing` stays one 4-byte field (the entry stays 28
bytes; the flag takes a free bit), so a reader that wants one holder is
unchanged and one that wants every holder tests one bit. The list costs
8 bytes per group and 4 per declaration, only for groups that share a
name: nothing for the single-declarator declarations that are nearly
all of them. A list per entry would repeat the group for every name of
the specifier (`std::map<K, V> a, b;` has four), and a mark without the
list would leave the client to rebuild the group from source or from
the declaration-extent table, another opt-in table (§19.5). Carried:
the snapshot section's `groups` and `group_decls` (§18.10.1) and the
module image `refs` section's trailing groups (§18.10.2).

#### 18.3.2 Function-prototype parameter text owners (WP-4702)

A parameter of a function type that does not declare a function or lambda —
for example, in a default template argument (`template<class T, typename
Pred = bool (*)(const decltype(*value<T>()) &)> bool has();`), a template
parameter type (`template<bool (*P)(...)>`), an alias target (`using F =
...`), a `typedef`, a callback field (`Ret (*callback)(...)`), a nested
callback inside a function parameter (`void sort(T *, T *, int (*cmp)(const
T *, const T *))`), a class-template partial-specialization pattern
(`template<class R, class... A> struct traits<R (*)(A...)>`), a function
type nested as a template argument (`Fn<R(Arg &)>` as a field, variable,
function parameter, or nested inside another `Fn<...>`), or a doubly-nested
prototype (`void (*(*)(A))(B)`) — is still represented as a `ParmVar` and
still claims the written-reference rows inside its own parameter-declaration
(preserving `enclosing` and all existing dumps). Because no function
declaration adopts it, its AST `ctx` remains the surrounding lexical scope
(often a namespace or class), which does not identify the declaration whose
source text holds the prototype.

To publish the canonical text-owning declaration without changing row
ownership, `WrittenRefs` keeps a sparse sorted side table
`proto_param_owners: Vec<(DeclId, DeclId)>` mapping each claimed
function-prototype `ParmVar` to its canonical real text-owning declaration:

- `WrittenRefs::prototype_param_owner(param: DeclId) -> Option<DeclId>`
  returns `Some(owner)` for a recorded, claimed function-prototype
  `ParmVar` and `None` for non-prototype declarations (including real
  function and lambda parameters, whose AST `ctx` is already their owning
  function), for unowned prototype parameters, or when recording is off.
- `WrittenRefs::prototype_param_owners() -> &[(DeclId, DeclId)]` returns
  all recorded `(param, owner)` pairs sorted by `param`.
- `WrittenRefs::text_owner(decl: DeclId) -> DeclId` returns
  `prototype_param_owner(decl).unwrap_or(decl)`.

**Invariants and ownership rules.** Every key is a `DeclKind::ParmVar` and
every value is a real declaration — never another `ParmVar` and never a
non-owning lexical scope (`TranslationUnit`, `Namespace`, `LinkageSpec`,
`Export`, `RequiresExprBody`). Prototype parameters parsed inside a
non-owning scope (or inside an out-of-line declarator qualifier scope such
as `S::f`) are held in a parse-time pending list until a real declaration
claims them; if no declaration claims them they are never published
(`prototype_param_owner` returns `None`, `text_owner` returns `param`).

- **Templates, control-flow declarations, and friend classes.** For a
  template, the owner is its templated pattern declaration (matching
  `enclosing`). For template heads (template-parameter defaults and
  non-type template parameter types), `catch` and range-`for` variables,
  and friend class declarations, the owner is the outermost claiming
  declaration (the template pattern, the enclosing function, or the
  befriending class), not an inner declaration. For a late-parsed default
  argument of an adopted function or friend parameter, the owner is the
  owning function or friend.
- **Lambdas.** For a prototype inside a lambda (parameters, return type,
  or body), the owner is the closure's call operator (`CXXMethod`), which
  has no `decl_extent` (consistent with real lambda parameters).
- **Non-template tag head attributes.** Non-template class and enumeration
  declarations claim prototype parameters in their head attributes (for
  example `struct alignas(sizeof(void (*)(Num))) AL {};`) for the
  declared tag without changing `WrittenRef::enclosing` rows.
- **Unowned shapes.** Explicit instantiations of function and variable
  templates (`template void hi<void (*)(Tag)>(void (*)(Tag));`,
  `template int v<void (*)(Tag)>;`) declare nothing (§18.3), so prototype
  parameters inside them stay unowned (`prototype_param_owner` returns
  `None`).

Nested prototypes never chain to another `ParmVar`: an outer declaration's
claim assigns every prototype `ParmVar` created after its mark that is
pending or whose current owner existed at or before the mark.
`has_unclaimed` inspects both pending prototype parameters and
`proto_param_owners` alongside `entries` and `token_less` so template-head
claims run even when every reference in the template head was claimed by a
prototype parameter. `truncate` drops both claimed and pending prototype
parameters created after its mark. When recording is off,
`proto_param_owners` stays empty with zero allocation and no AST or digest
change. Carried in PCH snapshots
(`WrittenRefsSection::proto_param_owners`, §18.10.1, `FORMAT_VERSION` 265)
and module declaration images (`RefsRec::proto_params` and the
`PROTO_PARAM` word tag, §18.10.2, `IMAGE_VERSION` 170), validated on
restore.

### 18.4 Roles

`RefRole` is `#[repr(u8)]` and covers the full set; stage 1 fills
`Expr`, `Member` and `Nns`, and `Concept` for a concept-id parsed as an
id-expression; stage 2 (WP-1931) fills `Type`, `Template`, `Base` and
`MemInit`; stage 3 (WP-1932) fills `UsingDecl`, `UsingDirective`,
`NamespaceAlias`, `Elaborated`, `SpecTarget`, `Designator` and
`Redecl` (added by stage 3), `Concept` for a type-constraint, and
`Template` for a deduction guide's name; stage 6 (WP-2820) adds and
fills `Operator` and `UdSuffix` (§18.13); WP-3688 adds and fills `Label`
for written label uses.

| role | dump | example (bracketed) | stage |
|---|---|---|---|
| `Expr` | `expr` | `x = [f](y);` `&[g]` `[Enumerator]` `case [E]:` capture `[[x]]{}` `[operator==](a, b)` | 1 |
| `Member` | `member` | `a.[m]` `p->[m]()` `p->~[X]()` (a class's destructor) `a.[operator+](b)` | 1 |
| `Type` | `type` | `[T] x;` `new [T]` `static_cast<[T]>(e)` `sizeof([T])` `catch ([E]&)` `typename A::[type]` `struct [S]* p;` (an existing class) `using enum [E];` `p->~[T]()` (a pseudo-destructor) | 2 |
| `Template` | `template` | `[vector]<int>` CTAD `[pair] p{1,2};` `X<[vector]>` `a.template [f]<int>()`; a deduction guide's name `[Pair](T, T) -> Pair<T>;` (stage 3) | 2, 3 |
| `Nns` | `nns` | `[a]::[b]::f()` `[T]::x` `[Enum]::e` `[alias]::f()`; declarator-ids in stage 3 | 1 |
| `Base` | `base` | `struct D : [B]` | 2 |
| `MemInit` | `mem-init` | `D() : [B](1), [m](2) {}` | 2 |
| `UsingDecl` | `using-decl` | `using a::[f];` `using typename T::[X];` `using B::[B];` `using Ts::[f]...;` `using enum lib::[Color];` | 3 |
| `UsingDirective` | `using-directive` | `using namespace [n];` | 3 |
| `NamespaceAlias` | `ns-alias` | `namespace x = a::[b];` | 3 |
| `Elaborated` | `elaborated` | `friend class [Y];` `friend void [f](int);` `friend [KT]<S>;` `friend [Al];` `friend typename KT<T>::[type];` `friend [T];` `class [X];` `enum class [E] : int;` naming an existing entity, `friend struct N::[G];` (a declaration; `class [X]* p;` is `type`, stage 2) | 3 |
| `SpecTarget` | `spec-target` | `template <> struct [hash]<T> {};` `template class [vector]<int>;` `template void [f](int);` `template void S<int>::[g]();` | 3 |
| `Concept` | `concept` | `template <[C] T>` `[C] auto x` `{ e } -> [C]`; a concept-id as an expression (`static_assert([C]<int>)`, `requires [C]<T>`) from stage 1 | 1, 3 |
| `Designator` | `designator` | `{ .[field] = 1 }` `{ .[a].[b] = 1 }` `{ [field]: 1 }` `__builtin_offsetof(S, [a].[b])` | 3 |
| `Redecl` | `redecl` | `void A::[f]() {}` `void [f]() {}` after `void f();` `int C::[x] = 0;` `struct C::[In] {};` `A::[A]() {}` `A::~[A]() {}` repeated `typedef int [U];` or `using [U] = int;` | 3 |
| `Operator` | `operator` | `s [+] s` `a [!=] b` (rewritten) `m[[]1]` `f[(]x)` `p[->]m` `m[,] 4` `[++]m`; `[new] T` `[delete] p` `[delete[]] p` `::[new] T` `[co_await] e` (stage 6c) | 6 |
| `UdSuffix` | `ud-suffix` | `12[_k]` `1.5[_f]` `'x'[_c]` `"ab"[_s]` `R"(r)"[_s]` | 6 |
| `Label` | `label` | `goto [l];` `&&[l]` `asm goto ("" : : : : [out]);` | WP-3688 |

Not in the table: a declaration's own name at its declaration (an
unqualified first declaration, including a first `friend class Y;`, and
label declarations `l:` and `__label__ a, b;`, which are §19
declaration-extent rows), keywords, attribute names, module names,
built-in operators, and implicit references with no written token
(implicit conversions and constructor calls, range-for iterator
operations, coroutine and structured-binding helpers, the bodies of
defaulted comparisons; §18.13.1). An operator token that selects a
function is an `operator` entry (§18.13).

**Declaration targets (WP-4215).** A written declarator-id,
class-head-name, enum-head-name, friend declarator or type name, explicit
or partial specialization, or explicit instantiation that redeclares or
targets an existing entity has exactly one ordinary entry with role `Redecl`,
`SpecTarget` or `Elaborated`. Its qualifier points to the last
component of the written nested-name-specifier. An unqualified name has
no qualifier. A bare leading `::` and a component written as a type
specifier keep their qualifier conventions in §18.11. This covers every
written declaration with a
`decl_qualifier(d)` except a using-declaration, and every occurrence in
`explicit_inst_qualifiers(d)`. It includes unqualified redeclarations
such as definitions after forwards, repeated function prototypes,
repeated `extern` variables, and repeated typedef, alias and
alias-template declarations. A rejected explicit instantiation of a
class template keeps its own declaration extent and written name when
its template-id identifies a specialization (WP-4391).

`WrittenRefs::declared(id)` gives the declaration whose name the
entry records. It names the written redeclaration or specialization,
the `Friend` declaration for a friend, or the specialization or member
that keys `explicit_inst_qualifiers` for an explicit instantiation.
`enclosing` still names the lexical holder (§18.3). The declared link
is identical with keys enabled and disabled and is carried by PCH
snapshots and BMI declaration images. A dependent qualified member
friend such as `friend int legacy::KT<T>::m();` can have `entity = None`
and `REF_DEPENDENT` while `declared(id)` names its written `Friend`.

**Verification (WP-4262).** With `KILN_VERIFY_WRITTEN_REFS=1`,
written references and declaration extents enabled, kiln checks the row
count, qualifier and declared link against the declaration and
explicit-instantiation qualifier records. The unqualified check uses
name locations in extents for declarations linked to a previous
declaration and for later written occurrences kept under one declaration
ID. Each checked name must have one declarative row. Its `declared(id)`
must name the written declaration, or the `Friend` node when a function
or tag shares its written name with a friend declaration.

Compiles without declaration extents skip these declaration-target
checks. The unqualified check skips declarations without a name extent,
the first occurrence under an unlinked declaration ID, and unqualified
friend type declarations that name an existing type without creating a
redeclaration node, such as `friend class Y;`, `friend KT<S>;`,
`friend Al;` and `friend T;`.

Label uses (`RefRole::Label`, WP-3688): `goto l`, `&&l`, and each label
operand of `asm goto` record a `Label` entry at the label identifier's
token with `entity` set to the function's (or enclosing block's
`__label__`) `LabelDecl` and `how` `Unqualified` (`None` / `UNRESOLVED`
when `&&l` is rejected outside a function). A non-`__label__` label
first mentioned by a forward jump updates its `LabelDecl` location to
its `l:` definition when defined (as clang). Computed `goto *p` records
no `Label` entry for `*p` (only the expression's own entries and any
`&&l` that feeds it). Inside a template pattern, labels are
function-local and resolve at definition to the pattern's `LabelDecl`,
with no per-specialization (`SpecRef`) or keyed (`SubstRef`) rows (the
same rule as local variables and parameters). `AstNames::decl_key` gives
every label a unique stable key (`f()::l`, with `#2`, `#3`, ... for
multiple `__label__` declarations of one name in a function). Carried in
PCH snapshots (`FORMAT_VERSION` 191) and module declaration images
(`IMAGE_VERSION` 104).

Stage-1 recording sites (all in `kiln_parse` unless noted):

- id-expressions (`parse_id_expression_rest`, `parse_operator_id_expression`):
  plain and qualified names, enumerators, `&f`, `case E:`, template-ids
  (the template name; its arguments are their own entries), operator-
  and literal-operator-ids, `X::~X()` in a member function; the pack
  named by `sizeof...(pack)` (`parse_sizeof_pack`, WP-1932: found by
  the identifier accounting of §18.8);
- member access (`parse_member_access_suffix`): `.`/`->` names,
  qualified members, `template` members (role `template` since stage 2),
  operator-function-ids, `p->~X()` naming a class's destructor (a
  pseudo-destructor is a stage-2 `type` entry);
- nested-name-specifier components preceding them
  (`parse_nested_name_upto`): namespace, namespace-alias, class, enum,
  typedef, template-id and dependent components, each with its own
  entry and `qualifier` link; a `decltype(...)::` component has no
  entry (its operand's names have their own) and the component after it
  has the `qualifier` `SPECIFIER`, with the `decltype` keyword as its
  `specifier_lo` (WP-2828, §18.11.2); so has the component after a
  splice-scope-specifier `[: r :]::` (the `[:`) or a
  splice-specialization-specifier `template [: r :]<...>::` and
  `typename [: r :]<...>::` (the `template` or the `[:`); a
  pack-index-specifier `Ts...[0]::` is a component: the pack's name is
  an `nns` entry that qualifies the next one (WP-1934);
- lambda captures (`kiln_sema::lambda::capture`, parse path only):
  `[x]`, `[&x]`, `[x...]`, enclosed by the declaration containing the
  lambda-expression (the closure type is not a written declaration); an
  init-capture declares a name and is not an entry.

The entity of an id-expression or member name comes from the built
expression (`DeclRefExpr`, `MemberExpr`; implicit casts and
`ConstantExpr` peeled). When the expression is an overload set
(`UnresolvedLookupExpr`, `UnresolvedMemberExpr`) the entry is made at
the name with no entity and remembered against the set's `ExprId`; the
overload-resolution funnels (`finish_overload_ref`,
`resolve_member_call`, address-of-overload resolution) patch
`entity`/`found` once with the winner. An unqualified template-id
that names member function templates (`s<char>()` inside a member) is
rebuilt as an implicit member access: the remembered set moves to the
rebuilt `UnresolvedMemberExpr` (`WrittenRefs::retarget`) before
`resolve_member_call` patches it. A concept-id parsed as an
id-expression (`ConceptSpecializationExpr`) records role `concept` with
the concept as entity. A set that is never resolved
(a dependent call in a pattern, a call that failed) stays without an
entity. Patching runs only outside instantiation (instantiation builds
new expressions; their entries are stage 4).

Stage-2 recording sites (WP-1931; all in `kiln_parse`, entries made by
`Sema::note_written_type_found`):

- type-names in a decl-specifier-seq or type-specifier-seq
  (`simple_type_name_spec`, the injected-class-name arms of
  `parse_type_name_spec`), so every context that parses one: simple
  declarations and members, parameters, return types (also trailing),
  conversion-function-ids, every cast (`static_cast<T>`, `(T)e`,
  `T(e)`, `T{e}`), new-expressions, `sizeof`/`alignof`/`noexcept`/
  `decltype` operands, template arguments,
  exception handlers, typedef and alias-declaration targets, default
  template arguments;
- template-ids in type contexts and CTAD placeholders
  (`parse_template_type_name`, `parse_qualified_type_rest`,
  `parse_ctad_placeholder`): the template name, role `template`, entity
  the class or alias template; template template arguments and
  parameter defaults (`at_template_name_arg`,
  `parse_template_template_param_default`): role `template`, the
  qualifier's components recorded as `nns` when the argument scan did
  not record them;
- the last component of a typename-specifier (`typename A::B::[type]`;
  the earlier components are `nns`);
- an elaborated-type-specifier that refers to an existing type
  (`parse_tag_specifier` with `TagUse::Reference`, a class or enum
  that existed before the specifier), role `type` when it declares
  nothing. A specifier that redeclares a tag first introduced by a
  hidden friend has a stage-3 `elaborated` row owned by the new
  declaration, including in a parameter, member, variable or
  template argument. Other declaring forms such as `struct S;` and
  `friend class Y;` are also stage 3;
- a pseudo-destructor's type name (`p->~T()` with `T` a scalar typedef
  or a template parameter; from the built `CXXPseudoDestructorExpr`),
  role `type`, entity the typedef or template parameter (with any
  using-shadow in `found`, and a `SpecRef` when a dependent destructor
  name resolves at instantiation, WP-4668); in a qualified
  pseudo-destructor-name `p->[S::]F::~Q()` (WP-1934) both `F` (a
  type-name, not a nested-name-specifier: looked up as the access looks
  it up, `Sema::pseudo_destructor_first_type`) and `Q` are role `type`,
  qualified by `S`'s last component (or `::`), a simple-template-id's
  template name as the entity, both dependent under a dependent `S`;
- a class destructor call's written type name (`p->~X()`, `p->~error_type()`,
  `p->N::~X()`, `p->N::S::~Alias()`, `p->~X<args>()`, `X::~X()`,
  WP-4668): alongside the tilde `member` (or `expr` for `X::~X()`) row
  naming the `CXXDestructor` (which remains first and keeps the §18.11.1
  `MemberExpr` join unchanged), a companion `type` row at the same range
  and `tilde` lead carrying the written type's entity (typedef, alias,
  class, or template), any using-shadow `found`, the qualifier and
  `REF_MEMBER` flag matching the lookup step that found the type
  (qualifier, qualifier prefix, object class, or lexical scope), lookup
  provenance (`how`, `udir`, routes), and the same lookup-time mark;
- a pack-index-specifier that begins a nested-name-specifier
  (`typename Ts...[0]::type`, WP-1934): the pack's name, role `nns`,
  entity the pack, qualifying the next component;
- base-specifiers (`parse_base_specifier`): role `base` on the class
  name, on the template name of a template-id base (its arguments are
  their own entries) and on the last component of a qualified or
  dependent base;
- mem-initializer-ids (`parse_mem_initializer`): role `mem-init` on a
  member, a base, a delegating constructor's class name, and the
  template name of a template-id base. An identifier's entry is made
  before its arguments are parsed and filled once the initializer's
  target is known (`Sema::resolve_written_mem_init`).

Stage-2 rules. The entity of a type name comes from the type's sugar
(`written_type_entity`): the typedef, alias, template parameter,
injected class, class or enum; a template-id's or CTAD placeholder's
template; a pack-indexing type's pack. `found` is the using-shadow
lookup found when a using-declaration brought the type or template in
(a simple type name keeps no using sugar, so the site re-runs the
name's lookup only while recording). A dependent type name
(`typename T::type`, `T::base_type` as a base, a member of an unknown
specialization) has no entity and `DEPENDENT`; a name that names no
type (an error) has none and `UNRESOLVED`. A base or mem-initializer
written as a template-id is first recorded as a type name and its
outermost name re-roled (`WrittenRefs::set_role`). A type-name's entry
follows the entries of its template arguments and follows its
qualifier's entries, as an id-expression's does. Every stage-1 rule
applies unchanged: `enclosing` comes from the same claims, macro names
carry `exp=`, pattern names are recorded once, default arguments once
at their written site.

Stage-3 recording sites (WP-1932; all in `kiln_parse`, entries made by
`Sema::note_written_decl_name`, `note_written_using_declarator`,
`note_written_designator` and `note_written_type_found`):

- using-declarations (`parse_using_declaration`) and
  using-enum-declarations (`parse_using_enum`), role `using-decl`
  (WP-4236):
  - `using a::f, b::g;` produces one `Using` declaration per
    using-declarator. Each declarator gets one terminal `using-decl`
    entry over its unqualified-id (an operator-function-id is one entry;
    `using B::B` names the inherited constructor), after its qualifier's
    `nns` entries, and all rows of that declarator (qualifier `nns` and
    terminal `using-decl`) are claimed by (`enclosing`) the `Using`
    declaration that `Ast::shadow_using(s)` returns for each of its
    introduced shadows ([namespace.udecl]/1). The entity is the first
    declaration the using-declarator introduced (the target of its first
    using-shadow; with no shadow, the first declaration a qualified
    lookup of the name finds): `using N::f;` with two overloads names
    the first declared. `found` is none. `typename`, a pack
    (`using Ts::f...;`) and a dependent qualifier give no entity and
    `DEPENDENT` (an unresolved using-declaration); a name the
    qualifier's scope does not declare gives `UNRESOLVED`.
  - `using enum [qual::]E;` records `E`'s name with role `using-decl`
    (after any qualifier `nns` entries), and claims its rows under the
    `UsingEnum` declaration that `Ast::shadow_using(s)` returns for each
    introduced enumerator shadow ([enum.udecl]/1).
- using-directives (`parse_using_directive`), role `using-directive`:
  the nominated namespace name, after its qualifier's entries
  (`using namespace ::A::B;`). The entity is what a namespace-only
  lookup of the name finds ([namespace.udir]/1: only namespace names are
  considered, so a function of the same name does not hide it); a
  namespace alias names the alias. None found: `UNRESOLVED`;
- namespace alias definitions (`parse_namespace_alias`), role
  `ns-alias`: the target's last component, after its qualifier's
  entries, by the same namespace-only lookup ([namespace.alias]/1); the
  alias's own name is a declaration and has no entry;
- redeclaring declarator-ids (`note_declarator_ref` after
  `act_on_declarator`, `act_on_member` and function definitions), role
  `redecl`: a declarator-id naming an existing entity in the same scope
  or through a qualifier ([dcl.meaning.general]/2: `void A::B::f() {}`, `int C::x =
  0;`, `A::A() {}`, `A::~[A]() {}` over the class name after `~`,
  `A::operator int()` over the whole conversion-function-id) names the
  first declaration of the entity it redeclares, after the qualifier's
  `nns` entries when qualified (`Declarator::id_link`). So does a
  class-head-name or enum-head-name in a definition after a prior
  declaration (`struct
  C::In {};`, `template <> struct S<int>::In {};` naming the member of
  the specialization, [class.pre]/3). A qualified declarator-id that
  matches no declaration (diagnosed) has no entity and `UNRESOLVED`
  (`DEPENDENT` when the qualifier is dependent). A function
  definition's entry is made after its body, so it follows the body's
  entries (sort by `range` for source order);
- elaborated-type-specifiers and friend declarations, role
  `elaborated`: a declaring elaborated-type-specifier
  (`parse_tag_specifier`, [dcl.type.elab]/2) or opaque enum
  declaration that names an entity declared before it (`struct S;`
  after `S`, `enum class E : int;` after `E`), a friend class or
  function declaration that redeclares an earlier one (`friend class
  F;`, `friend void g(int);`), and every qualified friend (`friend
  struct N::G;`, `friend void N::h();`, [class.friend]) name its
  first declaration. A first declaration's name (`struct Fresh;`, an
  unqualified `friend class Unseen;` that declares the class) is the
  entity's own and has no entry. A friend through a dependent
  qualifier (`friend class T::X;`, `friend void T::f();`) has no
  entity and `DEPENDENT`. A friend function template specialization
  (`friend void f<>(int);`, [temp.friend]/1.3) is `elaborated` too,
  its entity the template whose specialization it befriends: the one
  its declaration matched, not the first that lookup of the name found
  (`f(T)` and `f(T, int)` are two templates; WP-3008), outside a
  template and in one when it depends on nothing of the template
  (`friend void f<int>(int);`, matched at the definition as clang's
  `CheckFunctionTemplateSpecialization` matches it). In a template
  pattern with dependent template arguments or type (`friend void
  f<>(T);`) the match waits for each specialization of the class
  (`templ/subst/decls.rs` `friend_decl`): the entry has no entity and
  `DEPENDENT`, its found set (§18.12) the function templates lookup of
  the name found, which are what each instantiation selects from
  (closed: no argument-dependent lookup; clang's
  `DependentFunctionTemplateSpecializationInfo`), and each
  instantiation adds a row naming the specialization befriended, found
  as its template (§18.9.4). The entry keeps the template argument
  list's `<` and `>` (§18.11.2: the arguments are kept nowhere else
  until the match). Sema patches the parser's entry once it has
  matched (`Sema::note_written_spec_template`,
  `note_written_friend_spec`, a sema exception to §18.1). A friend that
  is a member of every specialization of a class template
  ([temp.friend]/5: `template <class T> friend void S<T>::f();`, which
  clang does not model, `-Wunsupported-friend`) names the member of the
  class pattern its qualifier names, as an out-of-line member
  definition's qualifier names one ([temp.spec.partial.member]/1): the
  primary template's when the template-id's arguments are the friend's
  own parameters, each once, renamed or not; a partial
  specialization's own member when they are that partial
  specialization's arguments with its parameters renamed (`S<T *>::f`,
  a different entity from `S<T>::f`); then the member classes after it
  (`S<T>::In::g`); then the member named, of the friend's kind (a member
  function template when the friend has a template head of its own) and,
  among overloads, of the friend's type with its parameters renamed to
  the pattern's (`Sema::member_friend_pattern_member`, WP-3008). A
  qualifier that names no single pattern (`S2<T, int>::f`, matched per
  specialization only), a member the pattern does not declare and
  overloads the type does not tell apart leave the entry `DEPENDENT`;
- specialization targets, role `spec-target`: the template name of an
  explicit specialization ([temp.expl.spec]/1), a partial
  specialization ([temp.spec.partial.general]/1) and an explicit
  instantiation definition or declaration ([temp.explicit]/2, `extern
  template` included), after the names in its template argument list:
  a class template's in `parse_class_template_id_tag`, a function or
  variable template's in `parse_specialization_declarator_id`. Its
  entity is the primary template; for a function template, the one the
  declaration matched by deduction, which `note_declarator_ref` takes
  from the declaration (the specialization's template, or sema's
  explicit instantiation target): lookup may find several overloads
  and the parser records the first (WP-3008). An explicit instantiation or
  specialization of a function template written without a template
  argument list (`template int f(int *);`) is matched by deduction, so
  sema says what it named: the function template, or, for an explicit
  instantiation of a member of a class template specialization
  (`template void S<int>::g();`, `template S<int>::S();`, `template
  int S<int>::n;`), that member (`Sema::note_written_inst_target`, a
  sema exception to §18.1: the target is known only after matching;
  the parser records the entry once the declaration is done). An
  explicit instantiation of a function or variable declares nothing:
  its names are enclosed by the context around it;
- type-constraints (`parse_concept_name_or`), role `concept`: the
  concept name of a type-constraint in a template parameter list
  ([temp.param]/2), of a constrained placeholder (`C auto x`,
  [dcl.spec.auto.general]/1) and of a compound requirement's
  return-type-requirement (`{ e } -> C`, [expr.prim.req.compound]/1),
  qualified or not, after the names in its template argument list;
- designators (`parse_designators`, the GNU `field:` form), role
  `designator`: each field designator's identifier ([dcl.init.aggr]/3.1;
  `.a.b` and `.a[0].b`, a C99 extension, one entry per member). The
  entry is made at the designator with `MEMBER` and no entity
  (`DEPENDENT` inside a template, else `UNRESOLVED`) and remembered by
  its location (`WrittenRefs::defer_designator`); the initialization
  check (`Sema::designated_field`'s caller in `kiln_sema::init`) patches
  it once it finds the member in the aggregate's class
  (`resolve_written_designator`, the second sema exception: the
  aggregate is known only there). Outside instantiation
  (`inst.stack.is_empty()`), the last patch wins: a member of an
  anonymous union or struct is the member named
  ([class.union.anon]/1), not the anonymous member that contains it,
  and in overload resolution the chosen candidate's check runs last; a
  designator of a dependent aggregate or dependent initializer keeps its
  main entry `DEPENDENT`, and one naming no member stays `UNRESOLVED`.
  During template instantiation (`!inst.stack.is_empty()`, WP-4256), a
  `DEPENDENT` designator records its per-instantiation outcome
  (`resolve_written_designator`, `note_written_spec_designator`;
  §18.9.4): when resolving through an anonymous union or struct member
  path, `resolve_written_designator` records only once `direct` is true,
  so only the innermost named member (`Field`) gets the row (never an
  intermediate anonymous member), with `naming_class` set to its
  enclosing aggregate record; resolved designators record `SpecRef`
  (`spec=`) rows in ordinary template instantiations (including
  `requires`-expression requirements outside a key scope), keyed
  `SubstRef` (`key=`) rows under an active key scope (such as
  `PartialMatch`), or in-place resolution during a current-instantiation
  rebuild (`resolve_written_ci_name`); designators whose initializer
  remains dependent after substitution (e.g. inside a generic lambda
  body or a pending/dependent braced non-type template argument) record
  `SUBST_DEPENDENT` keyed rows under an active key scope, or
  `NotReached` marks during an `EmptySweep` of an empty pack expansion;
  on failure (`note_written_spec_designators_failed` /
  `note_written_spec_init_list_designators_failed`), SFINAE contexts
  (including partial-specialization deduction and failing
  `requires`-expression requirements) add no `SpecRef` row and
  explicitly poison any active key scope (`key_scope_poison`), while
  hard non-SFINAE errors record `(unresolved)` (`REF_UNRESOLVED`,
  `entity = None`) `SpecRef` rows (and poison any active key scope); and
  a missing pattern entry triggers a `SpecMiss` backstop
  (`note_written_spec_miss`);
- offsetof member-designators (`Sema::act_on_builtin_offsetof`, a
  sema site: only member lookup knows the member), role `designator`:
  each member name of `__builtin_offsetof(T, a.b[i].c)` and of the
  `offsetof` macro that spells it ([support.types.layout]/1; `a`, `b` and
  `c` are three entries), with `MEMBER` and the member lookup found (the
  member written, past the anonymous members on its way: the `Field`
  node of `ExprArena::offsetof_designator` for the name, §6), or
  `UNRESOLVED` when it names nothing: a name lookup did not find, and
  every name after a component that failed (a member not found, a
  bit-field, a subscript of a non-array, an operand that is not a
  complete class; WP-2471). In a template pattern whose designator is
  deferred to instantiation (a dependent operand type or a
  value-dependent index), the names are resolved as clang's
  `BuildBuiltinOffsetOf` resolves them at the definition: a name into a
  type that is not dependent is looked up there and has its member
  (`offsetof(S, a.b[N].c)` names `S::a`, `M::b` and `In::c`), each name
  from the first dependent type on is `DEPENDENT`, as is one into a class
  not complete at the definition (the table instantiates nothing), and a
  name not found there, with every name after it, is `UNRESOLVED`
  (WP-2471);
- deduction guides (WP-2100; `note_declarator_ref` on a
  `SpecialName::DeductionGuide` declarator), role `template`: the
  guide's own name names the class template ([temp.deduct.guide]/1),
  as the template-id after `->` does (stage 2).

Stage-3 rules. Every stage-1 rule applies: one entry per written name,
`qualifier` links to the qualifier's last component, macro names carry
`exp=`, a pattern's names are recorded once with dependent ones
`DEPENDENT`, and instantiation records nothing. The entity of a
declarative name is the first declaration of what it names (a
using-declaration's, a redeclaration's, a friend's), so all the names
of one entity have one entity id however many redeclarations there are.
`Redecl` is new in stage 3; `RefRole`'s other values were reserved by
stage 1.

### 18.5 Speculation, macros, templates, PCH

- **Speculation.** kiln's parser never re-parses consumed tokens:
  disambiguation (`kiln_parse::tentative`) is a side-effect-free token
  scan that classifies names without building or recording anything, and
  late-parsed regions (default arguments, default member initializers,
  member function bodies) are replayed exactly once. So a name has one
  entry however often it was classified, and an abandoned scan leaves
  none. `mark()`/`truncate(mark)` exist for any future rollback (they
  also drop pending overload patches and deferred designators); none is
  needed in stages 1 to 3 (a parenthesized qualified declarator-id
  `int (C::x) = 0;` and a declaration statement `C::T(u);` are
  classified by the scan and recorded once by the kept parse).
- **Macros.** `range` holds the token locations the lexer gives, so an
  entry for a name from a macro body or argument has a macro-expansion
  location and the source manager maps it to its spelling and expansion
  points as for diagnostics. Its end is the name's spelling end, in the
  inclusion the spelling is in: a header's text is spelled in the range
  its `#include` entered, not the buffer's own range
  (`header-macro-span.cpp`, WP-3918).
- **Templates.** Inside a pattern, a non-dependent name has its entity
  as resolved at definition; a dependent name (`DependentScopeDeclRefExpr`,
  dependent members, a dependent call's callee, a dependent
  nested-name-specifier component, a dependent type name) has `entity: None` and
  `DEPENDENT`. Instantiation adds no main-table entry: what a
  dependent name resolves to in each specialization goes to the
  separate per-specialization table (stage 4, §18.9), so the main
  table's entry shape and its one-entry-per-written-name rule do not
  change. What lookup found at the definition, before any
  specialization, is the entry's found set (§18.12). Default arguments
  and default member initializers are entries once, at the written site.
  The pack's name in a pack-indexing expression (`ts...[0]`,
  [expr.prim.pack.index]) names the pack (`ts@`), as it does in the
  expansion `ts...` and as the pack-index-specifier `Ts...[0]` names
  `Ts`: only the indexing is dependent (WP-2721; clang's
  `PackIndexingExpr` holds a `DeclRefExpr` to the pack). A member
  variable template's specialization (`d.twice<7>`) has the template as
  its found set and keeps its template arguments (the member access's
  `member_extra`) outside a template as inside one (WP-2724).
  **A template-id with dependent arguments** whose template name is not
  dependent (WP-3009): lookup at the definition resolved the template
  name ([temp.names]/2, [temp.res.general]/1), and when that decides
  what the name denotes, the entry names the template, with no
  `DEPENDENT` and no per-specialization rows: a class or alias
  template (`n::K<T> x;`, a `template` entry, stage 2), a concept
  (`C<T>`, `concept`) and a variable template (`n::v<T>`, an `expr`
  entry; `n::S::w<T>` and `n::D<int>::w<T>` in a class that is not
  dependent; `v<T>` after `using n::v;`, the template, as the
  non-dependent `v<int>` and a function template-id's found set keep
  no using-shadow).
  None of them is overloaded, so each specialization is that
  template's whatever the arguments ([temp.dep.expr]/3 makes the
  expression dependent, not the name). A function template-id
  (`n::g<T>(t)`) is an overload set: which template, and which
  specialization of it, is decided per specialization by overload
  resolution, and an unqualified one may gain candidates by
  argument-dependent lookup; it stays `DEPENDENT`, its found set
  (§18.12) the templates lookup found. So is a friend function template
  specialization with dependent arguments (§18.4), whose candidates are
  matched per specialization. A member template of a dependent class
  (`n::D<T>::template w<U>`, `T::template f<U>`) stays `DEPENDENT` with
  no definition-context lookup.
  **The rule, every form (WP-3405).** The template name of such a
  template-id has its one entry at the name token (§18.1: the whole
  template-id is no second entry; its arguments' names are their own
  entries, before it), and a rename of the template claims it with the
  rule a rename already uses: an entry whose `entity` or `found` is the
  template (the non-dependent `n::v<int>` names the specialization,
  `found` the template; the dependent `n::v<T>` names the template), and,
  for a function template-id, an entry of `entries_finding` (§18.12.1).
  So the entry is the template's in each context: qualified and
  unqualified, through a using-directive (`udir=`, §18.7.3) or a
  using-declaration; a type context, a template argument (`n::I<n::v<T>>`),
  a default template argument, an unevaluated operand, a
  requires-expression; a concept-id in a requires-clause, a nested
  requirement, a type-constraint, a constrained placeholder and a
  return-type-requirement; nested template-ids (`n::v<m::w<T>>`: `w` and
  `v` each name their template, `w`'s entry first). A member variable
  template of the current instantiation ([temp.dep.type]/1) follows the
  rule §18.12.2 gives members of the current instantiation: class member
  lookup at the definition found it, and that result is final
  ([temp.dep.type]/6) in a class without a dependent base, and also in
  one with a dependent base when the class declares the name itself:
  class member lookup returns the declaration set of a class that
  declares the name, before any base, dependent or not, so a base's
  member of the same name is hidden ([class.member.lookup]/2; WP-3450).
  So `mw<T>`, `S::mw<T>`, `this->mw<T>` and `this->template mw<T>` name
  the template (the last two with `MEMBER`; a using-declaration's shadow
  in `found`), in a nested class of a class template too. A
  using-declaration in the class of a non-dependent base's member is a
  declaration of the class (`using P::pw;`: `this->pw<T>` names `P::pw`,
  `found` the shadow); one of a dependent base's member (`using
  B<T>::mw;`) is not, as only the instantiation resolves it. Only when
  the class does not declare the name and has a dependent base, which
  could supply it, does a `this->` name stay `DEPENDENT` with its found
  set and `+base` (the instantiation looks it up again). A member function template stays an overload set
  (`this->template mf<T>()`: `DEPENDENT`, its found set), and a member
  template of an unknown specialization (`t.template w<T>` with `t` a
  `D<T>`) has no definition-context lookup. A partial specialization's
  member is its own. An entry that names its template has no
  per-specialization rows (§18.9): each specialization is that template's,
  and a client that needs the specialization forms it from the
  template and the arguments.
- **PCH and modules.** Stage 5 (§18.10) carries both tables in PCH
  snapshots and module images: a TU restored from a snapshot continues
  the prefix's table, and an importer built from an image merges the
  module unit's entries, as a replay of the unit records them. A
  source whose names could not be carried (recording was off when its
  snapshot or image was made) is listed by `unrecorded()`, never a
  silent gap.

### 18.6 The dump

`-fkiln-dump-written-refs` (with `-fsyntax-only` or any compiling mode)
prints, after diagnostics' end of the TU, one line per entry:

```
<line>:<col>-<line>:<col>  <role>  '<spelling>' -> <entity> [found=<decl>] [q=<line>:<col>|q=::[<line>:<col>]|q=specifier[:<line>:<col>]] [tilde=<line>:<col>] [expr=<line>:<col>] [close=<line>:<col>] [args=<line>:<col>-<line>:<col>] [in=<enclosing>] [shared=<decl>,...] [dep] [would-be-dep] [rewritten] [reversed] [inexact] [exp=<line>:<col>] [how=<how>] [udir=<ns>@<line>:<col>] [adl-ns=<ns>,...] [adl-cls=<class>,...] [adl-enum=<enum>,...]
```

Positions are the spelling locations of `lo` and `hi` (the end column
is one past the name's last character), prefixed with the file's base
name and `:` when not in the main file. `<spelling>` is the source text
of the range. The fields after `exp=` are the lookup provenance
(§18.7.5). `<entity>`, `found=` and `in=` print the declaration's
qualified name (lambdas as `(lambda)`; a function or template
parameter unqualified; anonymous structs/unions and other unnamed tags
print each enclosing scope once and use only the file's base name in
`at <basename>:<line>:<col>`, never a cwd-relative command-line path,
WP-3895) and `@<line>:<col>` of its location; no entity prints `(dependent)` or `(unresolved)`; `in=(tu)`
for the translation unit. `q=` names the qualifier entry by its start
position; `q=::` is followed by the position of the leading `::` when
it was recorded (always, since WP-2326; §18.11.2), `q=specifier:` by
the first token of a `decltype(...)::` or splice specifier (WP-2828),
and `tilde=` gives the `~` of a destructor name; `expr=` the
expression's location of an entry whose range was mapped into one
location space (where it is spelled, §18.2.1); `close=` the `]` or `)`
of a subscript or call operator entry, `would-be-dep` an entry carrying
`REF_WOULD_BE_DEPENDENT` (§18.2, §18.9.1), and `rewritten` and `reversed`
its flags (§18.13); `inexact` an entry whose range is only the name's
first token (§18.2.1); `args=` the `<` and `>` of a friend function
template specialization's template argument list (§18.11.2);
`shared=` the rest of the declarator group that holds a `GROUP` entry
with `in=` (§18.3.1). A `static_assert` prints `static_assert@` and its
keyword's position, a using-directive `using-directive@` and the
position of its `using` (WP-3901). A
ud-suffix's position is a column inside its
literal token. `exp=` is the outermost expansion point of a name written in
a macro. The harness directive `written-refs: <golden>`
(spec/harness.md) compares this dump with a golden file. The developer
switch `KILN_WREF_RAW`, read from the run's environment (spec/driver.md
"Front-end library entry"; `WrittenRefs::set_raw_dump`), prefixes each
line with `#<raw> `, the raw location of the name's start.

Tests: `crates/kiln_ast/src/written_refs.rs` (entry size, off records
nothing, claims, truncation), `crates/kiln_parse/tests/written_refs.rs`
(off and on, `enclosed_by` on stage-2 and stage-3 entries),
`crates/kiln_parse/tests/written_refs_accounting.rs` (§18.8),
`tests/conformance/written_refs/` (one per role family of every stage,
the worked example, macros, tentative parses, overload patching,
dependent names, error recovery; stage 3: `using-decls`,
`using-directives`, `redecls`, `elaborated`, `spec-targets`,
`concepts-decl`, `designators`, `guides`, `decl-macros`,
`decl-dependent`, `decl-tentative`, `decl-errors`; stage 4: the
`inst-*` tests, §18.9.7; WP-3008: `friend-spec` (friend function
template specializations matched, dependent and never instantiated),
`friend-member` ([temp.friend]/5 friends of a primary's and a partial
specialization's members), `spec-target-overloads` (an explicit
specialization and instantiation of the second of two overloaded
templates), `var-template-id` (variable template-ids with dependent
arguments); WP-3405: `template-id-dependent-args` (every context and
form of §18.5's rule, nested ids, function template-ids' found sets,
`T::template x<int>`), `template-id-current-inst` (members of the current
instantiation, with and without a dependent base, an unknown
specialization, a partial specialization's member);
WP-3450: `this-member-dependent-base` (the class's own member variable
template with a dependent base, with and without `template`, hiding a
dependent base's, in a nested class; using-declarations of a dependent
and a non-dependent base's member; data and static members; overload
sets the class or a non-dependent base declares),
`template-id-concepts`, and the carriage goldens `template-id-pch`,
`template-id-pch-include`, `template-id-module-image` and
`template-id-module-replay`; `crates/kiln_parse/tests/written_refs.rs`
`rename_claims_dependent_template_ids`, `label_uses_and_decl_keys`,
`member_using_shadow_records_found`, and
`member_using_shadow_templates_and_types_record_found`;
stage 6: the `operators-*` tests and `udl`, §18.13.9; WP-3688: `labels`,
`labels-module-image`, `labels-module-replay`, and
`crates/kiln_parse/tests/decl_extents.rs`
`label_decl_extents_forward_local_and_attributed`; WP-3731:
`member-using-shadow`, `member-using-shadow-template`,
`member-using-shadow-module-image`, `member-using-shadow-module-replay`).

### 18.7 Lookup provenance (WP-2130)

How each written name was found: the lookup kind, the using-directive
an unqualified or qualified lookup went through, and the associated
namespaces and entities of an argument-dependent lookup. Tooling clients
read it to make a first edit right (a rename across a using-directive,
or an unqualified call that argument-dependent lookup resolves, is
edited differently); it is an observation of lookup and never changes a
lookup result.

#### 18.7.1 Contract

- **Same switch as the table.** Recorded only when
  `ParseOptions::written_refs` is on. Off, §18.1 holds unchanged: one
  branch per recording site, nothing allocated (the provenance walk is
  never called, argument-dependent lookup collects nothing extra), and
  snapshots and images are as §18.1 says.
- **The entry stays 28 bytes**: `how` is one byte in the entry's former
  padding (§18.2). The using-directive and the argument-dependent set
  live in a sparse side table keyed by `WrittenRefId`, with the sets
  interned (one copy per distinct set), so an entry with neither costs
  nothing extra. Carried with the entries in snapshots and images
  (§18.10); `truncate` drops the side rows of the entries it drops.
- **Read access**: `WrittenRef::how`, `WrittenRefs::using_directive(id)`
  (the directive's `DeclId`), `WrittenRefs::adl_set(id)` (an `AdlSet`:
  `namespaces()`, `classes()`, `enums()`), `WrittenRefs::adl_set_id(id)`
  (equal ids are equal sets).
- **Where the facts come from.** Never from Sema state set by one
  function and read by another. The scope walk and the qualified
  namespace search return their provenance as a value beside their
  result (`Sema::lookup_name_provenance` and `lookup_qualified_walk`: the
  walks of `lookup_name` and the qualified search, with the
  directive each nominated declaration came through and the class scope
  the walk stopped in); argument-dependent lookup returns its
  associated set and the functions it found that ordinary lookup had
  already found (`AdlFacts`) to `resolve_unresolved_call`, which applies
  them to the call's entry once overload resolution has chosen. The
  facts are taken at the parser sites §18.1 and §18.4 already use, when
  the entry gets its entity (when it is made, when overload resolution
  patches it, when a mem-initializer-id is filled), so they never come
  from instantiation or from implicit names. The walk is re-run at the
  recording site with the found declaration's name, because the sema
  actions that build a name expression return the expression, not their
  lookup result: it is the same pure (`&self`) function over the same
  scopes, and its answer is used only when it found the same entity (by
  first declaration), so a disagreement leaves the default `how` and no
  directive rather than a wrong answer.

#### 18.7.2 `how`

`RefLookup` (`#[repr(u8)]`; dump spelling in parentheses):

| value | meaning |
|---|---|
| `None` (`none`) | no entity: a dependent name or a failed resolution (`flags` tell which) |
| `Unqualified` (`unqualified`) | the scope walk ([basic.lookup.unqual]) |
| `Qualified` (`qualified`) | lookup in the scope a nested-name-specifier names, a leading `::` included ([basic.lookup.qual]) |
| `Member` (`member`) | class member access, `.` or `->` (an `operator->` chain included), with or without a nested-name-specifier of its own ([basic.lookup.qual.general]/2, [class.member.lookup]) |
| `Adl` (`adl`) | the selected function was found only by argument-dependent lookup ([basic.lookup.argdep]) |
| `Both` (`both`) | ordinary lookup and argument-dependent lookup both found the selected function |
| `Builtin` (`builtin`) | the entity is an implicit builtin function declaration (`__builtin_*`, a library builtin used before its declaration) |
| `Injected` (`injected`) | lookup found an injected-class-name ([class.pre]/2, [temp.local]/1): a class's own name inside it or a class derived from it |

The rule, per role that stages 1 and 2 fill:

- **`Expr`, `Concept`**: `Unqualified` or `Qualified` by the qualifier
  link; a call's name is refined to `Adl` or `Both` (§18.7.4); an
  implicit builtin is `Builtin`. A lambda capture is `Unqualified`.
- **`Member`** and a member template's **`Template`** entry (`a.template
  f<int>()`): `Member` (the `MEMBER` flag). The components of a
  nested-name-specifier written inside the member access (`a.B::m`)
  are `nns` entries with their own rule.
- **`Type`, `Template`, `Nns`**: the scope walk or the qualified lookup
  ([basic.lookup.general]/4 type-only for a type-specifier,
  [basic.lookup.qual.general]/1 for a component before `::`):
  `Unqualified` or `Qualified`, `Injected` when what was found is the
  injected-class-name of the class whose scope the walk stopped in or of
  one of its bases (`S` inside `S`'s members, `S<T>` inside the class
  template `S`, `B` inside a class derived from `B`), or, after a
  qualifier naming class `C`, `C` itself or a base of `C`. A
  pseudo-destructor's type name (`p->~T()`) is looked up as a type
  ([expr.prim.id.dtor]): `Unqualified` or `Qualified`.
- **`Base`**: the type-only lookup of [class.derived.general]/2 from the
  class-head: `Unqualified`, `Qualified` or `Injected` by the same rule.
- **`MemInit`**: [class.base.init]/2 looks an unqualified identifier up
  in the scope of the constructor's class first: a member is
  `Unqualified`; a base or, for a delegating constructor, the class
  itself is found as its injected-class-name, so `Injected`; a qualified
  one is `Qualified` (or `Injected` by the qualified rule).

The rule per role that stage 3 fills (WP-2131), by the same mechanism
(the walk re-run at the recording site with the lookup kind the
construct uses):

- **`UsingDecl`**: `Qualified` (a using-declarator always has a
  nested-name-specifier, [namespace.udecl]/1); the walk is the ordinary
  qualified lookup ([basic.lookup.qual]), so a namespace member found
  through a using-directive of the nominated namespace names the
  directive ([namespace.qual]/2).
- **`UsingDirective`**, **`NamespaceAlias`**: `Unqualified` or
  `Qualified` by the qualifier link, the walk considering namespace
  names only ([namespace.udir]/1, [namespace.alias]/1), and a directive
  when a namespace was found only through another using-directive.
- **`Redecl`**, **`SpecTarget`**: `Unqualified` or `Qualified` by the
  qualifier link; an unqualified explicit specialization or
  instantiation inside a namespace finds its template by the scope
  walk, so a directive is named when one brought the template in.
- **`Elaborated`**: `Unqualified` or `Qualified` by the link, the walk
  considering tag names for a class or enumeration ([dcl.type.elab]/2,
  [basic.lookup.elab]) and ordinary names for a friend function.
- **`Concept`** (a type-constraint): as stage 1's: `Unqualified` or
  `Qualified`, with the directive rule.
- **`Designator`**: `Member` (the `MEMBER` flag): the member is found
  in the aggregate's class, as a member access's.
- **`Template`** of a deduction guide: `Unqualified` (the guide is
  declared in the class template's scope, [temp.deduct.guide]/3).

Every entry without an entity is `None`.

#### 18.7.3 The using-directive

`using_directive(id)` is set when the unqualified walk or a qualified
namespace lookup found the entry's declaration only because a
using-directive nominated the namespace it is a member of
([namespace.udir]/2, [namespace.qual]/2), and names that directive:

- the scope where the walk stopped (or the qualifier's namespace) gives
  the declaration from its own members first: then there is no
  directive, even when a directive also nominates a namespace with the
  same declaration;
- a **block-scope** directive, one in a **namespace** and one at **file
  scope** are recorded the same way; the walk reaches each one where
  [namespace.udir]/2 makes its namespace's members visible;
- a **transitive chain** (`using namespace b;` where `b` contains `using
  namespace a;`, [namespace.udir]/4): the innermost link, the directive
  that nominates the namespace the declaration is a member of (`using
  namespace a;` in `b`). When two chains reach the namespace, the one
  the walk reached it through first (kiln's visible-directive order:
  innermost scope first, each scope's directives in declaration order,
  a nominated namespace's own directives right after it);
- an **inline namespace** is not a directive: a member of an inline
  namespace of `N` is found as a member of `N` ([namespace.def.general]/7),
  so `using namespace N;` reaching `N::v1::x` names that directive, and
  `x` written inside `N` names none. A directive written in an inline
  namespace of `N` counts as `N`'s;
- a **using-declaration** is not a directive: `using a::f; f();` has the
  using-shadow in `found` (§18.2) and no directive. A using-declaration
  in a nominated namespace (`namespace b { using a::f; } using namespace
  b; f();`) has both: `found` the shadow, the directive the one naming
  `b`;
- a member found in a class scope, a local name, a template parameter
  and an injected-class-name never have one.

The directive is found from the namespace whose directives nominated the
declaration's namespace: the namespace-scope ones by its member lists
(every reopening, through linkage specifications and inline namespaces,
also when restored from a snapshot), the block-scope ones by the
block's scope; looked up once per (namespace, nominated) pair and
cached in the side table.

#### 18.7.4 Argument-dependent lookup

A call whose callee is an unqualified name that argument-dependent
lookup applies to ([basic.lookup.argdep]/1: not suppressed by a class
member, a block-scope function declaration or a non-function found by
ordinary lookup, nor by parentheses) gets, once overload resolution has
chosen:

- `how`: `Adl` when the winner (its template for a specialization) is
  one only argument-dependent lookup found; `Both` when ordinary lookup
  found it and argument-dependent lookup found it again (kiln compares
  by first declaration, as the candidate set does); else it keeps the
  ordinary `Unqualified`. For `Both`, `found` and the using-directive
  describe ordinary lookup's finding, because ordinary lookup alone
  already makes the call valid: an edit that keeps that path keeps the
  call, while the argument-dependent path depends on the arguments'
  types;
- `adl_set(id)`, whatever `how` is (also `none`, when overload
  resolution failed after the lookup ran): the associated set
  ([basic.lookup.argdep]/3) after the associated class template
  specializations were instantiated. Namespaces are primary contexts
  (the translation unit for the global namespace), classes and
  enumerations first declarations. The order is discovery order: the
  arguments left to right; within an argument's type, an entity before
  what it brings in (a class, then the class it is a member of, then
  the entities of its template arguments, then its bases, depth first
  in base-specifier order; an enumeration, then the class it is a
  member of); each class's and enumeration's innermost enclosing
  namespace when the class or enumeration is added; an inline namespace
  followed by its enclosing namespace, a namespace by its inline
  namespaces (/3, last sentences); every entity once. A pointer to
  function adds its parameter and return types' entities, a template
  specialization its own template arguments' (not a base's), an
  overload-set argument every candidate's;
- a **hidden friend** adds nothing to the set: it is found because its
  class is an associated class (/4.2) and is invisible to ordinary
  lookup, so a call that selects it is always `Adl`;
- an operator expression (`a + b`) whose overload resolution ran
  argument-dependent lookup (non-member candidates or a selected
  built-in candidate on a class or enumeration operand, §18.13.7,
  WP-2920, WP-3701) shares `Sema::adl_associated_set` /
  `Sema::adl_lookup_explained` and carries the same `how` (`Adl`,
  `Both`, `Unqualified`, or `Builtin`) and `adl_set(id)` on its
  `Operator` entry (and per-specialization rows). The
  operator-function-id written as a call (`operator+(a, b)`) is an
  `Expr` entry like any call.

A dependent call in a template pattern performs its argument-dependent
lookup at instantiation: its main-table entry has `None` and no set;
each specialization's resolution, with its `how` and its set, is a
per-specialization entry (§18.9.4).

#### 18.7.5 The dump

After `exp=` (§18.6), in this order and each only when present:

- `how=<how>` when `how` differs from the default the line already
  shows: `none` for no entity, `member` with the `MEMBER` flag,
  `qualified` with a `q=`, else `unqualified`. So the dump prints `adl`,
  `both`, `builtin` and `injected`, and any disagreement with the
  default;
- `udir=<ns>@<line>:<col>`: the nominated namespace's qualified name at
  the directive's location;
- `adl-ns=`, `adl-cls=`, `adl-enum=`, `adl-bring=`: the set's namespaces
  (`::` for the global namespace), classes and enumerations,
  comma-separated, each printed as `<entity>` is (using the file's base
  name and single enclosing scopes for anonymous members, §18.6,
  WP-3895), except that an unnamed class or enumeration prints as
  `(anonymous)@<line>:<col>` (its location names it); a list that is
  empty is not printed, and an empty set prints `adl-ns=` alone with
  nothing after it. When per-namespace bringers are recorded (§18.16,
  WP-3885), `adl-bring=` follows as semicolon-separated
  `<ns><-<b1>,<b2>` pairs in `adl-ns` order;
- `names=<n1>,<n2>` and `routes=...` (§18.16, WP-3885): `names=` lists
  the looked-up names when more than one was considered (`[over.match.oper]/3.4`);
  `routes=` prints `incomplete` when `ROUTES_COMPLETE` is clear, `none`
  for an empty complete route set (member or built-in selection), or
  comma-separated `ord(<scope>[,udir=<u@l:c>[><u@l:c>...]]-><found>)`
  (a directive chain joined by `>`, §18.16.4, WP-3961),
  `adl-ns(<ns>-><found>)`, `adl-friend(<class>-><found>)`.

#### 18.7.6 Cost

Off, the recording sites test one `Option` and nothing is allocated;
on, provenance costs one re-run of the pure lookup walk (§18.7.1) per
resolved name that names a class (as a type, template, base, nested
name or mem-initializer) or a namespace member while a using-directive
exists, plus the side rows. Measured on aarch64 with the harness
profile, five interleaved rounds, medians (base = WP-2120):

- `<bits/stdc++.h>` `-fsyntax-only`: off 1.14 s / 91.8 MB against base
  1.16 s / 91.7 MB; on 1.38 s / 151.5 MB against base-on 1.30 s /
  151.0 MB. 204 820 entries; the table grows from 5 879 696 to
  5 898 456 bytes (+18 760, 0.09 bytes per entry; 6 422 lines print a
  `how=`, 103 a `udir=`, 505 an ADL set).
- `SemaExpr.cpp` (LLVM) `-fsyntax-only`: off 5.77 s / 311.5 MB against
  base 5.85 s / 311.1 MB; on 6.38 s / 425.3 MB against base-on 6.27 s /
  422.8 MB. 345 918 entries; the table grows from 9 768 200 to
  10 015 680 bytes (+247 480, 0.72 bytes per entry; 19 539 lines print a
  `how=` (15 883 `injected`, 3 074 `both`, 529 `builtin`, 53 `adl`),
  4 116 a `udir=`, 4 452 an ADL set).

Off, the tracked memory totals are byte-identical to the base and the
time and peak RSS are within noise. Both dumps are identical to the
base's once the provenance fields are removed: provenance does not
change what lookup finds.

Tests: `crates/kiln_ast/src/written_refs.rs` (the entry is still 28
bytes, sets are interned, truncation drops side rows, off records
nothing), `tests/conformance/written_refs/provenance-*.cpp` (each `how`
value; using-directives in a block, a namespace and at file scope, a
transitive chain, an inline namespace, a using-declaration; ADL through
a class-type argument, an enumeration, a pointer to function, a template
specialization's arguments and a hidden friend, with each set derived
from [basic.lookup.argdep]/3 in a comment; a call both lookups find;
an operator-function-id call; a qualified name through a namespace
alias; a member found in a base; unresolved and dependent names).

### 18.8 Identifier accounting (WP-1932)

A completeness check over whole translation units, the basis of stage
5's completeness test (WP-1934): `crates/kiln_parse/tests/written_refs_accounting.rs`
parses a file with the table and the declaration-extent table (§19) on,
preprocesses it again on its own, and takes every identifier token of
the preprocessed stream whose spelling is in the main file. Each must be
one of:

- **an entry's range**: covered by the range of some entry (its
  spelling location);
- **a declaration's own name**: the first identifier of a §19 row's
  `name` span (the declared name, not its template arguments);
- **a documented non-name**: a keyword or builtin trait keyword
  (`kiln_parse::keywords::Keywords`), a contextual keyword (`final`,
  `override`, `pre`, `post`, `import`, `module`), an alternative token
  ([lex.digraph]: `and`, `bitor`, ...), an attribute name (an
  identifier at an attribute list's own level in `[[...]]`,
  `__attribute__((...))` (or GCC's `__attribute((...))`),
  `__declspec(...)` or the attribute operand of
  `__builtin_has_attribute(e, ...)`, or before `::` in one), an
  attribute's keyword argument (a lone identifier argument of an
  attribute that reads it as one of its own words, clang
  `attributeHasIdentifierArg` / `VariadicIdentifierArgument`:
  `mode(byte)`, `format(printf, 1, 2)`, `cpu_dispatch(atom)`,
  `enum_extensibility(open)`, `visibility`, `pcs`,
  `zero_call_used_regs`, `function_return`, GCC's
  `access(read_only, 1)`; and the builtin a builtin
  alias names, `__clang_arm_builtin_alias(__builtin_x)`), an argument of
  an attribute clang does not know (one kiln warns `unknown attribute
  '...' ignored` about, WP-2290): every identifier of an unknown
  `[[...]]` attribute's argument list, whose tokens clang skips, and a
  lone identifier first argument of an unknown GNU attribute
  (`__attribute__((x(mu)))`), which clang takes as an identifier
  argument (`ParseAttributeArgsCommon`), looking nothing up (a later
  argument of an unknown GNU attribute is an expression and counts),
  a label declaration (a `LabelStmt` definition `l:`, located from the
  AST rather than any identifier followed by `:`, WP-3699; the names of a
  `__label__` declaration; label uses `goto l`, `&&l`, and `asm goto`
  label operands are §18 `label` entries, WP-3688),
  an `asm` symbolic operand name (`[name]`), or a module name (after
  `module` / `import` up to `;`).

Macro names, directive text, `#pragma` text and the text of skipped
conditional blocks never reach the parser and are not counted. A file
with an error is skipped (its recovery records what it can, §18.4).
The default test runs over `tests/conformance/written_refs/` and a
pinned list of `tests/conformance` directories (`PINNED`: lookup,
classes, friends, virtual functions, list-initialization, lambda
captures, using-declarations, deduction guides, dependent types,
explicit specializations, instantiation, template names, variadics and
`templates/`: 733 files without errors, 58989 identifiers, about 5
seconds in a debug build) and wants nothing
left over; `KILN_REFS_DIR=<dir>` (an ignored test) runs it over a
directory tree and prints what is left grouped by the token before it,
`KILN_REFS_STRICT=1` making any leftover fail. A second ignored test
(WP-1934) accounts the host's libstdc++: a TU that includes
`<bits/stdc++.h>`, with the driver's `-std=c++26` search list,
predefines and feature queries, every identifier of every header the
parser sees counted (`KILN_REFS_TU=<source>` replaces the TU).

Over `tests/conformance` (WP-1932: 3388 files without errors, 311138
identifiers) the run found 2381 identifiers left over. The table gaps
it found were fixed there: the names of `sizeof...(pack)` (stage 1),
offsetof member-designators, and §19 rows for for-range-declarations
and expansion-statement variables and their bindings, a condition's
bindings, exception declarations, requires-expression parameters and
init-captures, and friend declarations that overwrote the row of the
class or member they name. WP-1934 fixed two of the three classes left
(82 identifiers): the type-names of a qualified pseudo-destructor-name
(`p->I::~I()`, `p->::N::I::~I()`, `t->T::~T()`,
`p->A<int>::~A<int>()`: 40) and the pack of a pack-indexing
nested-name-specifier (`typename Ts...[0]::type`: 10), §18.4. Run
again (WP-1934: 3404 files, 311991 identifiers), 32 are left, a row and
an ICE of their own:

- names in the arguments of thread-safety attributes
  (`guarded_by(mu)`, `requires_capability(mu)`, `acquire_capability(...)`:
  30), which kiln knows and skips unanalysed (WP-606), so their
  names were never looked up; recorded since WP-2170 (below);
- two diagnosed files on which the test's in-process front end panics
  in the Oven's `convert` (an integer to an `Opaque` type: WP-2141's
  ICE), reported as `panic` lines, not identifiers.

Run again after WP-2170 (WP-2220: 3412 files, 312994 identifiers), 8
are left: the two panics, and 6 identifiers in the arguments of
attributes clang does not know (`frobnicate_lock(mu)`,
`[[guarded_by(mu)]]`, `[[clang::guarded_by(mu)]]` in
`dcl.attr.grammar/thread-safety-attributes-unknown.cpp`). Those are
not names: clang takes a lone identifier argument of an unknown GNU
attribute as an identifier argument and skips an unknown `[[...]]`
attribute's tokens, looking nothing up, so the table rightly has no
entry; since WP-2290 the test counts them as non-names (the documented
set above). Run again (WP-2290: 3481 files, 318645 identifiers),
nothing is left (the two panics are gone since WP-2173). Narrowing the
label-definition excuse from any `ident :` token to actual `LabelStmt`
locations in the AST (WP-3699; `ident_before_colon_excuse_only_covers_label_defs`)
exposed 0 leftovers across `tests/conformance` (3657 files, 334160
identifiers) and host libstdc++ `<bits/stdc++.h>` (387763 identifiers). The
pinned set is unchanged (733 files, 58989 identifiers, nothing left).

Over the host's libstdc++ (WP-1934: GCC 14's headers on aarch64 Linux
through `<bits/stdc++.h>`, 387763 identifiers) nothing is left. The
first run left 13, all non-names, now in the documented set above:
GCC's `__attribute((...))` spelling (`__abi_tag__`, `__unused__`: 8)
and the access mode of GCC's `access` attribute (`__read_only__`,
`__none__`: 5).

**Thread-safety attribute arguments (WP-2170).** While the table
records, the arguments of the GNU thread-safety attributes (clang's
`LateParsed` set: `guarded_by`, `pt_guarded_by`, `acquired_after`,
`acquired_before`, `lock_returned`, `locks_excluded`, the
`*_capability` and `*_lock_function` / `*_trylock_function` /
`*_locks_required` / `assert_*_lock` families, 26 names) are captured
at their `(` up to the matching `)` (the tokens the off path skips)
and parsed for their names alone: a comma-separated list of string
literals and assignment-expressions, unevaluated, with every
diagnostic they produce dropped, and the attribute keeps no argument
either way, so nothing is analysed and nothing else changes. When
they are parsed is clang's: an attribute in a class's
member-specification once the class is complete (after the member
function bodies of the outermost class, its entries claimed by the
member it belongs to, a member function's in its scope with `this`),
so it names members declared after it; one on a function declarator
elsewhere with its parameters in scope; any other where it is
written. The `[[clang::x(...)]]` spellings are parsed where they are
written already (clang does the same) and are unchanged. A name the
arguments' lookup does not find is the entry an undeclared name gets
anywhere else (§18.2, WP-2291): `UNRESOLVED`, printed `(unresolved)`,
and so is a member name after it (`guarded_by(m.x)` with `m`
undeclared); kiln gives no diagnostic, where clang 19 and 22 reject the
undeclared identifier (the arguments are not analysed, WP-606). A
dependent argument of a class template's member (`guarded_by(T::mu)`)
is `DEPENDENT`. The forms clang accepts with a
`-Wthread-safety-attributes` warning record what lookup finds, as any
name does: an argument naming a variable whose type is not a
capability (`guarded_by(i)` with `int i`), a `pt_guarded_by` of a
member that is not a pointer; a string literal argument
(`guarded_by("mu")`, which clang ignores as invalid) contains no name
and has no entry. No pattern node is remembered for them (§18.9.4):
no instantiation rebuilds an attribute's arguments, so a dependent one
has no rows, and a module image carries the entries without one.
Off, the arguments are skipped as before: the test is one branch at
the attribute's `(`.
`tests/conformance/written_refs/attr-thread-safety.cpp`, the API
test `thread_safety_arguments_are_entries` and the carry test
`thread_safety_arguments_keep_the_image`.

### 18.9 Stage 4: per-specialization entries (WP-1933)

In a template pattern a dependent name has one main-table entry with no
entity (§18.5). What it names is decided per specialization, at
instantiation ([temp.res.general]/1, [temp.dep.candidate]), and a
tooling client renaming `Vec::size` must also edit the `t.size()` of a
template instantiated with `Vec`. Stage 4 records, for each
specialization, what each dependent name of the pattern resolved to, in
a separate table: the main table keeps one entry per written name.

#### 18.9.1 Contract

A dependent pattern entry with no entity can carry
`WrittenRef::dependent_lookup_kind() == Some(DependentLookupKind::TypeMember)`.
This says that its qualifier denotes a dependent type, which an
instantiation resolves to a class or an enumeration, and that member
lookup in that scope is deferred to instantiation. The qualifier can be a
`decltype(...)::` specifier, a dependent type, class or alias template
specialization, a pack-index-specifier, or a splice of a direct type
reflection (`[:^^T:]::`). The classification also
applies to intermediate dependent names looked up in such a scope
(`T::type::m`) and to member template names
(`decltype(...)::template tm<int>`). A namespace qualifier or a
dependent splice whose category is still unknown does not establish
type member lookup. A name whose definition-time member lookup is
final does not carry the classification, even if its overload
resolution or template arguments depend on instantiation. Absence
of the classification conveys no lookup kind.

The pattern's dump prints `dep-lookup=type-member` after the entry's
`would-be-dep` flag (when present) and before its rewrite flags,
`inexact`, `exp=` and lookup provenance. Its qualifier link,
`how`, found set, routes and per-specialization rows retain their own
contracts. The pattern classification is carried in PCH snapshots and
declaration images. A PCH snapshot without the current dependent-lookup
policy is replayed. Version 153 of the declaration image requires the
classification for the supported patterns.

- **The table.** `WrittenRefs::specs()` yields the rows (`SpecRef`, 32
  bytes, a `size_of` unit test), keyed by (pattern entry,
  specialization):

  | field | type | meaning |
  |---|---|---|
  | `entry` | `WrittenRefId` (4) | the pattern's main-table entry: `DEPENDENT`, no entity; or a member qualifier's component the definition resolved and the instantiation looked up again in the object's class (below) |
  | `spec` | `DeclId` (4) | the specialization whose instantiation resolved the name, or the enclosing non-template function for an expansion statement inside one (§18.9.2) |
  | `entity` | `Option<DeclId>` (4) | what the name denotes there, as §18.2's `entity` (a function template's specialization, a class's first declaration, ...); `None`: unresolved (§18.9.3) |
  | `found` | `Option<DeclId>` (4) | what lookup found, when it differs from `entity` (the template of a specialization) |
  | `adl` | `Option<AdlSetId>` (4) | a dependent unqualified call's associated set in this specialization (§18.7.4), interned with the main table's sets |
  | `udir` | `Option<DeclId>` (4) | the using-directive ordinary lookup found `entity` (or `found`) through, as §18.7.3's: `None` when lookup found it directly, by argument-dependent lookup only (`how` `Adl`), or by qualified or member lookup |
  | `naming_class` | `Option<DeclId>` (4) | the lookup-context (naming) class ([class.access.base]/5, canonical first declaration via `Ast::first`) for a resolved `Member` or `Qualified` lookup in a class, including dependent member/class-scope operators (§18.13.6); `None` for unresolved, built-in, unqualified, ADL, namespace-qualified and enum-qualified rows (WP-3695) |
  | `flags` | `u8` | `MEMBER` (the entry's), `UNRESOLVED` without an entity; `REWRITTEN` and `REVERSED` for a dependent operator's resolution there, and `SPEC_BUILTIN` for one that selected a built-in candidate or applied no operator (no entity, `how` `builtin`, dumped `(builtin)`; §18.13.6) |
  | `how` | `RefLookup` | §18.7.2's `how` of the instantiation's lookup: `Member`, `Qualified`, `Unqualified`, `Adl`, `Both`, `Builtin`, or `None` without an entity |

  Not recorded per specialization: `Injected` (an injected-class-name
  names the pattern's class, which is not dependent).
- **Member qualifiers looked up again.** In `t.acme::B::f()` on a
  type-dependent object, the definition finds `acme` by unqualified
  lookup only, and the pattern's `acme` and `B` entries keep that
  resolution (namespace `acme`, `acme::B`). A specialization whose
  object's class has its own `acme` binds the qualifier there
  ([basic.lookup.qual.general]/2-3, spec/sema-templates.md "Dependent
  forms"): each component it formed so (`TemplState::relooked_nns`)
  gets a row on its resolved pattern entry when it names something else
  than the entry (`W::acme`, `W::acme::B`), with the member's row
  (`WB::f`). A specialization whose class has no `acme` adds no
  qualifier rows (WP-3406;
  `tests/conformance/written_refs/spec-member-qualifier-object-class.cpp`).
- **The using-directive.** Ordinary unqualified lookup of a dependent
  name runs at the pattern's definition ([temp.dep.candidate]/1,
  [temp.res.general]/1); only argument-dependent lookup runs at the
  point of instantiation. So the using-directive a row's declaration was
  found through is decided at the definition: when the pattern's entry
  is made, each namespace-scope candidate of the lookup is walked once
  (§18.7.3's walk, the scopes of the definition) and the directive it
  was found through, if any, is remembered per (entry, candidate); a
  row whose `entity` (or `found`, for a specialization of a found
  template) is one of them gets that directive. For an `Operator` entry
  (both non-dependent entries in `written_lookup_provenance` and
  dependent `pattern_udir` walks), the unqualified provenance walk skips
  class scopes (`Sema::lookup_operator_name_provenance`, sharing
  `Sema::lookup_operator_name`'s [over.match.oper]/3.2 rule), so a
  member `operator@` declared in an enclosing class does not stop the
  walk from reaching a namespace-scope using-directive (WP-3722). A
  dependent qualified or member name looks its name up in a class at
  instantiation (a namespace is never dependent) and gets none. A row
  whose `how` is `Both` keeps the directive of its ordinary half.
- **Kept once.** A row with the same content as a live row is not added
  again (a name rebuilt by two paths for one specialization, an alias
  template substituted twice with the same result). `naming_class` is
  part of a row's content (its `Eq`/`Hash` key), so two lookups resolving
  to the same inherited member through distinct lookup-context classes
  (for example `A<Der1>` and `A<Der2>` on an alias template) stay
  distinct rows. One entry can have several rows for one key where the
  key is a template (§18.9.2: an alias template, a default template
  argument, a concept), one per distinct resolution.
- **Order independence.** The set of rows does not depend on the order
  in which the specializations are instantiated; only the order of
  `specs()` (recording order) does. Clients and tests compare the rows
  sorted: the dump prints each entry's rows sorted (§18.9.5), and the
  API test compares sorted (pattern position, entity position,
  specialization position) triples. The dump prints a row's
  specializations (its key, its entity and `found`) with their
  canonical template arguments, scoped (§18.9.5), so two orders compare
  equal however each spelled the arguments (an alias, a
  using-declaration, a qualified name: [temp.type]/1 makes them one
  specialization).
- **Completeness** (WP-3919). The guarantee covers exactly these
  dependent entries (role and pattern node, §18.9.4), called *covered*:
  a dependent type (`PatternNode::Type`: a typename-specifier or a
  dependent template-id, role `type` or `template`; a dependent
  elaborated-type-specifier, role `type` in `struct T::Y *p` and
  `elaborated` in `friend struct T::Y;`) and the dependent
  components of its qualifier (role `nns`); a dependent template name
  written as a template template argument or default
  (`PatternNode::Template`, role `template`) and its qualifier's
  components; a dependent using-declarator (`PatternNode::Decl`, role
  `using-decl`) and its qualifier's components; and a dependent friend
  specialization named by an identifier (`PatternNode::Decl`, §23).
  These are covered wherever they are written, in particular in every
  kind of template-head: a class, function, variable or alias
  template's, a concept's, a member template's, and a generic lambda's
  in any context (a function or class template, a member of a local
  class, a nested lambda, a variable template's initializer, or no
  template at all; `written_refs/inst-alias-concept-head.cpp`,
  `inst-lambda-head.cpp`). An alias template's or a concept's rows have
  the template as `spec` (neither has specializations that are
  declarations, §18.9.2), one per distinct resolution. For a
  covered entry, no rows (`specs_of(entry)` empty) means no
  instantiation of this translation unit substituted it when the
  entry's occurrence and owning template or specialization have no
  applicable miss, and `unrecorded()` names no source of the entry
  (§18.10.3). Check `spec_misses()` for an occurrence at the entry's
  location or a broader anchor for its template or specialization.
  A miss at a delegated occurrence can name the template whose decision
  used it. A miss owned by the translation unit can affect any entry.
  Some checks are not instantiations (§18.9.2's last
  paragraph), and an alias specialization reused (§18.9.3) already has
  its rows keyed by the alias template. Failed partial matches and
  function deductions report lookups whose evidence they discard
  (§18.9.3). A partial specialization
  match is a check: its resolutions are covered only with keyed
  written refs on (`-fkiln-written-ref-keys`, §18.14), as rows under its
  `PartialMatch` key (`key=partial:...` in the dump); without keys a
  client cannot learn from the table which names a match resolved.
  Deduction-guide substitution is covered under §18.9.2 (WP-4189).
  A `std::meta::substitute` that succeeds is not such a check: the
  template-id it forms records its rows as any use of it would
  (§18.9.2). A member
  template's declaration substituted by its class's instantiation
  records nothing for the names that depend on the member template's
  own parameters (§18.9.4 "Further nodes"); and an entry in the
  template-head of a redeclaration that is not the first declaration
  (`ast.first(D) != D` for the entry's enclosing `D`; an out-of-line
  member template definition `template <class P> template <class T,
  typename T::X *Q> int C<P>::g(T) {}`, a function template declared and
  then defined) gets no rows: an instantiation substitutes the first
  declaration's head, whose entries get the rows. A client maps such an
  entry to the first declaration's head by parameter position. The
  types the redeclaration writes outside its template-head do get rows
  (WP-3919, `written_refs/spec-redecl-types.cpp`,
  `spec-redecl-conversion.cpp`, `spec-redecl-conversion-once.cpp`,
  `spec-redecl-member-var.cpp`, `spec-redecl-default-arg.cpp`): when the definition is instantiated,
  every declaration of a member function, function template or static
  data member other than its first (written outside a class, or as a
  friend of a class that is not templated; a friend naming a member of
  a class template, `template<class T> friend typename T::Y C<T>::m();`
  in a plain class, is not a redeclaration, in clang
  (`-Wunsupported-friend`) or kiln, and gets no row and no miss)
  substitutes its own return
  and parameter
  types (or the member's type) at its own occurrences
  (`Substituter::redecl_written_types` over `other_redecls`, each a
  SFINAE-quiet pass: a failure drops what it recorded and notes a
  miss), keyed by the member, the function template specialization or
  the static data member. The pass includes declarations in other openings
  of the same namespace (WP-4375) and through linkage and export
  declarations in that scope (WP-4389). A variable template's specialization
  does the same for the template's other declarations (`template <class T>
  extern typename T::Y vt;` and its definition each get a row), and a
  member variable template's out-of-line definition for its type and
  array bound (keyed by the member's specialization; the in-class
  declaration's rows are keyed by the class). An out-of-line conversion
  function definition takes its declared type from the in-class
  declaration when its exception specification is inherited
  ([except.spec]/5); the target it wrote is kept
  (`TemplState::conv_written_ret`, carried by a PCH snapshot and by a
  module image as its `conv_written` rows) and substituted instead, so it gets
  its own row there too, also when the two declarations spell the
  target through different sugar (`operator X()` in the class with
  `using X = typename T::Y;`, `operator typename T::Y()` outside;
  `written_refs/spec-redecl-conversion-sugar.cpp`). A default template argument inherited
  by a later declaration gets its row at the occurrence after the `=`
  that wrote it. A redeclaration's trailing
  requires-clause gets no rows by design: it is equivalent to the
  first declaration's ([temp.over.link]/7), whose check records the
  rows, and a client maps it by position, as for the template-head. A
  covered recording site accounts for every concrete resolution (WP-4192).
  Its primary outcome is a `specs()` row, a substitution-key row when
  there is no specialization row, or a miss when neither row can be
  placed. A specialization row may also have a keyed projection
  (§18.14.3). A substitution key that owns a concrete lookup accounts for
  its miss under that key (§18.14.11). When the lookup also has a
  specialization-row owner, a `SpecMiss` still names that owner. An
  unkeyed miss with no specialization names the nearest written template,
  falling back to the translation unit when the site cannot identify a
  written owner. A repeated resolution can reuse its existing row.
  These are the exemptions:

  - A failed substitution (SFINAE or a hard error). Rejected partial
    matches and function deductions can still report a miss (§18.9.3).
  - A discarded partial-ordering or pack-sweep trial. A distinct
    instantiation started during a trial still records its resolutions.
  - Temporarily, partial-specialization deduction with substitution
    keys off and a known pattern occurrence. When a successful partial
    match resolves a name whose written occurrence cannot be located
    precisely, an unkeyed match reports a miss at the partial
    specialization's template-id. A keyed match counts its own miss.

  An unresolved recovery row for a hard error remains available as in
  §18.9.3. A still-dependent name can carry its pattern node to the next
  substitution.
  **Out-of-line member definitions (WP-4212, WP-4222).** The declarator-id
  establishes the current instantiation for the preceding
  decl-specifiers. Rebuilding a leading return or variable type resolves
  qualified member names reached through the current instantiation —
  including concrete template-ids over current-instantiation members
  (`W<typename C<T>::type>::it`, `W<typename C<T>::type>::V`), aliases of
  non-dependent base members (`C<T>::In2::type`, `C<T>::In2::Q`), base
  enumerations (`C<T>::E::e1`), concrete base member templates
  (`C<T>::template Tm<int>::type`, `::Q`), and nested class templates
  (`O<T>::template C<U>::In::type`) — including in `decltype` operands
  and non-type template arguments. The existing pattern entry names the
  selected declaration, and any function selected when a call becomes
  non-dependent during that rebuild is recorded on its entry. Each entry
  keeps its spelling, qualifier, and enclosing declaration. These lookups
  happen at the definition. They produce a `SpecMiss` only when the
  rebuild cannot record the resolved occurrence, with the declarator's
  class supplying the enclosing written template while the member is
  being defined. When a qualifier resolves to a dependent member class
  that is not entered (`C<T>::In::` when defining a member of `C<T>`, or
  `O<T>::template C<U>::Own::`) or to a dependent alias/template-id, the
  qualifier component itself resolves at definition time while the final
  member name remains dependent and links its rebuilt node to the
  original out-of-line occurrence so later substitution records its
  outcome at that occurrence. When a leading return type has dependent type names,
  its base type specifier and declarator parts of the returned type
  keep their written names' raw locations in order (WP-4231).
  Substitution advances through the matching occurrences
  for each type, including when a macro supplies their spelling or the
  enclosing alias has a concrete canonical type. Exiting a
  requires-expression skips any of its requirements that substitution
  did not reach. A concrete resolution whose occurrence has no pattern
  link records a miss at that occurrence.
  When `template<> template<class U>` specializes a member function
  template, its generated first declaration retains a link to the
  in-class signature.
  Substitution uses that signature's written return or conversion type
  and parameter locations. An exception specification or inherited
  default uses its original expression and the argument levels of that
  declaration. Constraints are recorded where substitution or
  satisfaction evaluates them. A parameter the substituted signature
  cannot associate with a written parameter produces a miss at its
  location when a dependent name resolves there.
  **Not covered yet.** Member variable template specializations can
  silently drop repeated names from the in-class declaration (WP-4377).
  A client that relies on "no rows, never substituted" checks the
  relevant misses in `spec_misses()`. A miss identifies the affected
  specialization or written template and a source location. A miss
  keyed to the translation unit applies to the whole unit.
  **Covered expression & operator sites and "would have been dependent"
  entries (WP-3933):** dependent expression sites
  (`DependentScopeDeclRefExpr`, `CXXDependentScopeMemberExpr`,
  `UnresolvedMemberExpr`, non-synthetic `UnresolvedLookupExpr`, and
  overloaded `MemberExpr`, via `PatternNode::Expr`) and dependent
  operator / fold sites (`PatternNode::Oper`) are covered by the same
  `spec_misses()` fail-closed backstop (§18.9.4). In addition, a
  template-pattern expression or constructor member-initializer
  (`mem-init`) entry that resolves at definition time (`REF_DEPENDENT`
  is clear and `entity` is present, so it carries no `PatternNode::Expr`
  and records no `SpecRef` rows) carries `REF_WOULD_BE_DEPENDENT`
  (`WrittenRef::would_be_dependent()`, dumped `would-be-dep`) whenever
  it names a member of the current instantiation ([temp.dep.type]/1,
  [temp.dep.expr]/5: `this->m`, implicit `m`, `R::m`, `C<T>::m`,
  `other.m` where `other` has the current instantiation type, a member
  initializer `A() : m(...)`, a member of a non-dependent base accessed
  via the current instantiation, a member variable template of the
  current instantiation, or a member of a local class defined inside a
  templated entity, which is templated under [temp.pre]/8 but is not the
  current instantiation, is instantiated distinctly per specialization,
  and is marked as a precaution) or a name inside a member
  template or generic lambda inside a template that would be dependent
  if the enclosing template's arguments were unknown. Non-template code,
  concrete/global references inside a template (`::g()`, `Concrete::s`,
  `Concrete c; c.m`, `C<int>::s`, `Base::bs`), a member template's own
  parameters (`K` in `template<int K = s> int dt() { return K; }`),
  member templates of non-template classes, generic lambdas outside
  templates, and truly dependent (`REF_DEPENDENT`) entries do **not**
  set `REF_WOULD_BE_DEPENDENT`. A fail-closed tooling client can
  therefore tell apart definition-resolved template expressions whose
  specialization target may differ (`would_be_dependent() == true`) from
  ordinary non-dependent references.
  **Not covered yet** (no rows is not proof): dependent calls' overload
  sets beyond the covered expression/operator sites, every other role;
  and the noexcept-specifier of a
  redeclaration that is not the first declaration (an out-of-line
  member function's, a function template declared and then defined):
  the instantiation substitutes the first declaration's, so the types
  written in the redeclaration's get no rows and no miss; and a friend
  declaration of a function template written in a class template (or in
  a member class of one): its types are substituted with the class's
  arguments when the class is instantiated, and an instantiation of the
  function template does not substitute them again, so a hidden friend
  definition named later at namespace scope gets no rows and no miss
  for them. For those, no rows means only that none was recorded.
- **Off.** Recording sites test one map, empty when off
  (`has_pattern_nodes`, §18.9.4): nothing is allocated and nothing is
  recorded; §18.9.6 measures it.
- **Read access**: `specs()` (live rows with their `SpecRefId`),
  `spec(id)`, `spec_len()`, `specs_of(entry)` (an entry's rows),
  `specs_for(spec)` (a specialization's rows), `specs_at(entry, spec)` (rows
  for one occurrence and specialization, indexed on first use), `specs_naming(d)` (rows
  whose `entity` or `found` is `d`), `specs_by_entry()` (one pass, for
  clients that query many entries), `spec_adl_set(&row)`,
  `spec_misses()` (the misses, §18.9.4, in recording order). A rename of
  `d` edits the ranges of the main-table entries naming `d` and of the
  pattern entries of `specs_naming(d)`'s rows, and the entries whose
  found set has `d` (`entries_finding(d)`, §18.12.1), which also cover
  templates no specialization of which is instantiated.
- **Snapshots and images.** Carried with the main table (§18.10).

#### 18.9.2 The specialization

The key is the innermost instantiation the lookup runs for, read off the
instantiation stack (§8.4) from the innermost frame:

- a function template specialization's definition, implicit or by an
  explicit instantiation ([temp.explicit]/10): the specialization
  (`measure<Vec>`);
- a member of a class template specialization instantiated on use or by
  an explicit instantiation (a member function's definition, a static
  data member's initializer, a member class or enumeration,
  [temp.inst]/3-5, [temp.explicit]/11): that member of the
  specialization (`Table<Cfg>::lookup`); the members' declarations,
  instantiated with the class (a return type, a member typedef), and
  the class's other names: the class template specialization
  (`Table<Cfg>`);
- a function template's signature substituted with deduced or explicit
  arguments ([temp.deduct.general]/5): the specialization it forms
  (`len<Sized>`), which `get_function_spec_signature` sets as the key
  of the substitution it runs; the same specialization is set by
  `finish_function_spec_explicit` for a deferred dependent
  *explicit-specifier* (`explicit(expr)` on a constructor template,
  conversion function template, user-written deduction guide template,
  implicit deduction guide synthesized from a constructor or constructor
  template, synthesized alias deduction guide, two-level member template
  of a class template, or explicit specialization of a constructor or
  conversion function template, e.g. `<deduction guide for DE><n::S>`,
  `<deduction guide for GA><lib::A>`, `<deduction guide for H><lib::A>`,
  `CE<int>::CE<n::S>`, `Conv::operator A<lib::A>`, WP-3743, WP-3794).
  Synthesized alias and implicit deduction guides preserve their
  source's value-dependent `explicit(expr)` (synthesizing under a
  `BuildingDeductionGuides` frame, carrying pattern-node links on
  still-dependent rebuilt nodes across template-to-template guide
  synthesis and recording resolved lookups as described below) and record
  `Ast::instantiated_from`
  on their guide pattern back to the source guide or constructor pattern
  (so a client can follow `spec -> spec_info/instantiated_from -> guide
  pattern -> instantiated_from -> source guide/constructor pattern ->
  described_template`). Deduced-but-unselected candidates follow §18.9.3:
  a specialization whose deduction and `explicit(expr)` substitution
  succeed keeps its rows even if overload resolution later rejects it
  (including when `explicit(true)` excludes it from copy-initialization),
  while a substitution failure in `explicit(expr)` drops them.
  The alias deducibility check substitutes the alias's defaults,
  associated constraints and defining type. The rows of a successful
  check for a formed guide use that guide's specialization, including
  lookups in a chain of aliases. Independent nested instantiations
  and constraint owners within the check use their ordinary keys;
- a non-type template parameter's type substituted with prior template
  arguments (`PriorArgSubstitution`, [temp.arg.general]; also in a
  template-template parameter's head during template-template argument
  matching, WP-3743): for a bare constrained placeholder
  (`C<typename T::X> auto V`), whose type-constraint is an associated
  constraint of the template ([temp.param]/5), the constraint key below
  (the template's templated declaration, matching `C<typename T::X> U`
  and `ConstraintsCheck`, e.g. `ntf`, `K`, `vk`); for any other
  non-type parameter type (such as `decltype(mk(T{})) *P` or
  `typename T::X *P`), the template whose parameter it is (`KN`, `vn`,
  `TtpHost`), except for a function template's deduction, where
  `deduce_spec` re-keys the rows to the specialization it formed
  (`np<E, nullptr>`, `np_exp<n::S, nullptr>`, `ttp_fn<n::S, TtpArg>`)
  or drops them when deduction fails (`end_written_spec_deduction`,
  §18.9.3), as for a function template's default template argument;
- a variable template specialization's initializer ([temp.inst]/7): the
  variable template specialization (`scale_of<Feet>`);
- an alias template's aliased type: an alias template specialization is
  not a declaration ([temp.alias]/2), so the key is the alias template,
  one row per distinct resolution;
- a default template argument: the template whose parameter it is,
  except a function template's default that a deduction uses
  ([temp.deduct.general]/5): the specialization the deduction forms
  (`call<n::S, 4>`). That default is substituted before the
  specialization exists, so its rows are keyed by the template until
  the deduction ends; `deduce_spec` then re-keys them to the
  specialization it formed, or drops them when it failed
  (`end_written_spec_deduction`, §18.9.3). A call with the argument
  written explicitly substitutes no default and gets no row for it; a
  default function argument used by a call ([temp.inst]/12): the called
  function (`from<P>`, `Holder<P>::pick`); a default member initializer
  ([temp.inst]/4): the field of the specialization;
- a generic lambda's call operator, a member function template of the
  closure type ([expr.prim.lambda.closure]/3, WP-3718): its
  specialization (`outer(const One &)::(lambda)::operator()<Two>`). When
  the enclosing template is instantiated (`template void f<int>(int)`),
  the closure class's call-operator template pattern is substituted with
  the enclosing arguments **whether or not the lambda is ever called**
  (matching clang):
  - every name in the lambda's body (or default template argument /
    exception-specification / trailing return type, with `trailing_arrow`
    disambiguating repeated dependent types) whose dependence comes only
    from the enclosing template's parameters (for example `n::ov(T{})`,
    `adl_f(t)`, `n::ft(T{})`, `t.m()`, `T::k`, `typename T::ty`, `t + t`,
    or `this->mem_f(T{})` in `[](auto x) { return n::ov(T{}) + x; }`,
    including nested uncalled generic lambdas) gets its `DEPENDENT` entry
    and §18.12 found set in the pattern and its per-specialization row
    from that enclosing instantiation (`f<n::A>`, `Box<n::A>::run`,
    `nested<n::A>`) even when the lambda is never called. A qualified call
    to a single non-template function (`n::g(T{})` with `int g(int)`) is
    already resolved at the template definition (§18.12.2) and gets a
    non-dependent main-table row (`entity = n::g`, no `SpecRef`);
  - a name that still depends on the lambda's own parameters (`x.m()`,
    `n::ov(x)`, `n::g(T{}) + x`'s `+`) is rebuilt still dependent,
    becoming a further pattern node of the same entry (§18.9.4), and gets
    its per-specialization row keyed by each call-operator specialization
    (`f(int)::(lambda)::operator()<int>`) when the lambda is called;
  - every name written in a lambda's template-head requires-clause
    (`[]<class U> requires n::C<U> (U u) { ... }`) or trailing
    requires-clause (`[]<class U>(U u) requires n::C<U> { ... }`,
    `[](auto x) requires n::C<T> { ... }`), both inside a template and
    outside one, is enclosed by the lambda's call operator (§18.3) and
    follows the same rules as a function template's requires-clause:
    non-dependent entries (`n::C`, `U`, `T`) are resolved at definition,
    dependent entries get `DEPENDENT` and §18.12 found sets in the
    pattern, and their per-specialization rows are recorded when
    constraint satisfaction is checked (at a call, in SFINAE, or on
    conversion of a captureless generic or non-generic lambda to a
    function pointer, [expr.prim.lambda.closure]/9; constraints on an
    uncalled lambda are deferred per [temp.constr.atomic]/3), keyed by
    the closure's call operator (or conversion function) per the
    constraint rule below;
- a member template of a class template ([temp.mem]/1): its
  specialization, the innermost (`Box<Small>::convert<Wide>`), for every
  name of its body, dependent on the inner parameters or only on the
  outer ones. The client reaches the outer specialization as the key's
  enclosing class (`Ast` decl context: `Box<Small>`). A name in the
  member template's declaration gets a row for the class specialization
  (the class's instantiation substitutes the member template's
  declaration) and one for each member template specialization (its
  signature's substitution). A name in the member template's
  template-head that depends on its own parameters (a non-type
  parameter's type `typename T::X *Q` or `T::template Z<int> *Q`, a
  default argument `class U = typename T::X`, WP-3919) gets its row on
  the pattern's entry with the key a top-level template's head would
  have, the member template of the class specialization standing for
  the template: a member function template's rows are re-keyed to the
  specialization its deduction forms (`M3<int>::g<n::S, nullptr>`); a
  member class, alias or variable template's are keyed by the member
  template of the class specialization (`C1<int>::I`, `A1<int>::I`,
  `V1<int>::v`), as `KN`'s and `vn`'s are by the template. The same
  holds at any depth (a member template of a member template:
  `O<int>::M<long>::g<n::S, nullptr, n::S::X>`) and for a member
  template of a class template partial specialization
  (`PS<char, int>::g<...>`);

- an expansion statement (`template for`, [stmt.expand], WP-4313): inside a
  template instantiation (function template, member function of a class
  template specialization, generic lambda's call operator) each element's
  expansion already runs under that instantiation's frame, so dependent
  operators, calls, members, and nested types in the pattern body record
  their `SpecRef` rows (one per distinct resolution across elements) under
  that specialization; inside a non-template function (including an
  explicit specialization or non-generic lambda), where expansion runs
  outside any template instantiation frame, `Substituter::expansion_element`
  sets `spec_key` to the enclosing function at the current frame depth so
  each element's resolutions are keyed to that function (zero `spec-miss`),
  while nested template instantiations, concepts, partial specializations,
  and generic lambdas inside the body keep their own keys (`expansion-stmt.cpp`);
  the coroutine whose body holds the expansion keeps its own implicit suspends
  in the main table (`expansion-stmt-coroutine.cpp`);
- a name in a constraint, resolved by satisfaction
  ([temp.constr.atomic]/3: the atomic constraint's expression
  substituted with the satisfying arguments; [temp.constr.sat]): the
  declaration the constraint belongs to, the innermost constraint frame
  (`ConstraintSubstitution`, `ConstraintsCheck`, `ConceptCheck`)'s
  entity. That is the concept for the atoms of its
  constraint-expression, also when they are checked for a constrained
  declaration's `requires Sized<T>` (`Sized`); the constrained
  declaration for the atoms of its own requires-clause or
  type-constraint, a function or class template's templated declaration
  (`len2`), a member of a class template specialization as itself
  (`Box<V>::get`). The check of a function template's trailing
  requires-clause substitutes the function's parameters, so it records
  rows for the types written in the parameter declarations too, keyed
  by the template (`len2`), beside the specialization's own rows for
  them. The satisfying arguments are not in the key:
  satisfaction is a check, not a specialization ([temp.constr.decl]),
  and the rows are one per distinct resolution, as an alias template's.
  A check normally uses the same key for every caller. Alias deduction
  can give the same lookup a guide-specialization key. An alias RHS,
  constraint satisfaction, or atomic-constraint cache hit copies the
  recorded lookups for the cached arguments and constraint under the
  current owner. Either order of an alias-id use and alias deduction
  gives the same facts under each key. Snapshots carry the cached lookup
  facts with the semantic caches. Rows are kept once (§18.9.1). A
  requires-expression's requirements
  (`RequirementInstantiation`, and the `ConstraintSubstitution` frame of
  its body) are part of what contains it: of the constraint, or of the
  instantiation of a template whose definition has it (`if constexpr
  (requires { t.size(); })` in `body<V>`). A builtin trait's own check
  (its frame's entity is the translation unit) records nothing.

Frames inside an instantiation that are not one themselves (a lambda's
body substitution, a structured binding's initializer) are transparent.
Partial specialization matching, default-argument checking and
template template argument matching supply no specialization key of
their own. Covered concrete lookups in these frames use the outcome
rules in §18.9.1.
A deduction-guide transform without a guide specialization records its
resolved alias lookups on the written alias template. This includes a
source guide whose dependent names resolve while building the alias
guide. If the transform cannot attach a resolved row, it records a
`SpecMiss` at the written occurrence, with the nearest written template
declaration on the stack as its key. For an alias-owned transform that
key is the written alias template (WP-4189). A separate case is a
default argument substituted for an implicit deduction guide before
a specialization exists. Its miss names the synthesized guide
template. WP-4190 covers that default-argument contract and the
associated keyed rows.
`std::meta::substitute`
([meta.reflection.substitute]) forms its template-id under a
`MetaSubstitution` SFINAE frame of the template; the frames inside it
key the rows as for any use of that template-id (an alias template's
aliased type and a default template argument: the template; a
concept's satisfaction: the concept), and the frame keeps the rows
keyed by the template when the substitution succeeds (a failure drops
them, §18.9.3; WP-3919,
`tests/conformance/written_refs/inst-meta-substitute.cpp`). A partial
specialization match has no `specs()` key; with keys on it is recorded
in the keyed table, under its `PartialMatch` key (§18.14).

#### 18.9.3 Failures

- **Substitution failure** ([temp.deduct.general]/8) produces no
  specialization rows. When the SFINAE frame of a function
  template `ft`'s deduction ends (`in_sfinae_held`), the rows it
  recorded keyed by `ft` itself are dropped, and when it failed also
  those keyed by the specializations of `ft` it formed; a lookup that
  fails inside a SFINAE context records no unresolved row. The frame
  of a default template argument the deduction substitutes keeps its
  rows keyed by `ft` when it succeeds, until the deduction ends: they
  become the formed specialization's, or are dropped with a deduction
  that fails at a later step (§18.9.2). Rows belong to the
  specializations that are formed: every candidate whose deduction
  succeeds forms its specialization ([temp.over]/1), and keeps the rows
  of its signature and its default template arguments whether or not
  overload resolution then chooses it; a candidate whose deduction
  fails keeps none, and so does one whose deduction never runs: at
  clang compat 22 a function template candidate named without explicit
  template arguments is deferred while the set may still have a perfect
  match (`overload/defer.rs`, spec/sema-overload.md §4.4), and when a
  non-template candidate is that match the template is never deduced,
  so no specialization of it is formed and its signature records no row.
  At compat 19, or when no candidate is a perfect match, the deferred
  template is deduced and keeps its specialization and rows as above
  (`written_refs/inst-deferred-candidate.cpp`). What the
  real instantiations nested in the deduction recorded stays (a class
  template specialization instantiated while the signature was
  substituted is instantiated, [temp.inst]/2), as do an alias
  template's rows (§18.9.2). A discarded partial match can commit a
  failed attempt key (§18.14.12). A reached dependent lookup records a
  `SpecMiss` when the key does not cover the occurrence or when no key
  commits. A discarded function deduction still records a `SpecMiss`
  for each reached lookup (WP-4530). These misses name the written
  partial or function template, including for lookups reached through
  delegated substitutions. A caller's active key delegates to the
  committed partial attempt or counts a miss when an attempt reached a
  lookup without committing. A constraint check with its own
  Satisfaction evidence is recorded independently under that key.
  Reusing a class or variable template specialization bypasses partial
  deduction. The caller delegates to existing keys of unselected partials
  that fit the argument shapes and counts a miss for compatible partials
  whose evidence is missing or came from unrecorded source.
  A constraint's substitution
  (`ConstraintSubstitution`, `RequirementInstantiation`) is a SFINAE
  context too, but its frame drops nothing: what the satisfaction check
  resolved is recorded for the constraint's declaration whether or not
  the constraint is satisfied and whether or not the deduction around
  it succeeds (a function template's constraints are keyed by its
  templated declaration, not by the template the deduction frame
  drops). A name that fails there records no row.
- **An error** ([temp.res.general]/6: the program is ill-formed) keeps
  what the instantiation resolved: with kiln's error recovery, every
  name its rebuild reached, before the error and after it. The name
  whose rebuild failed, with an error diagnosed since that rebuild
  started and outside a SFINAE context, gets a row with no entity
  (`UNRESOLVED`). A rebuild given up without a diagnostic (a trial
  substitution) records nothing.
- **A reused alias substitution** records nothing again. An alias
  template specialization is a substitution, not an instantiation
  ([temp.alias]/2), and kiln substitutes it once per argument list (the
  sugared converted list at clang compat 22, the canonical one at 19;
  spec/sema-templates.md §4.10): its rows are recorded at that first
  substitution, keyed by the alias template (§18.9.2), and a later use
  of the same specialization takes the cached type and records none. A
  substitution that checked access, or whose error a SFINAE context
  trapped, is not cached and is redone (its rows are kept once,
  §18.9.1). When a declaration between two uses would change what the
  substitution finds (a better function for argument-dependent lookup
  of a dependent call in the aliased type), the program is ill-formed,
  no diagnostic required ([temp.dep.candidate]/1): kiln keeps the first
  result and its rows, as GCC does, where clang substitutes again at
  each use (`written_refs/inst-alias-first-use.cpp`). Default template
  arguments are not cached: each use substitutes them again.
- **A name that stays unresolved** at instantiation gets a row with no
  entity: a dependent call no viable function matched (with the
  argument-dependent set its lookup computed, §18.7.4), a member the
  class does not declare, a dependent type that names nothing.

#### 18.9.4 Recording sites

- **Pattern nodes.** While recording is on, the parse-time sites
  remember the pattern node each `DEPENDENT` entry was made from (the
  map `spec_nodes`, empty when off): `PatternNode::Expr(e)` for a
  dependent expression name (a `DependentScopeDeclRefExpr`, a
  `CXXDependentScopeMemberExpr`, the callee of a dependent call, an
  overloaded member access with dependent arguments) and
  `PatternNode::Type(q, loc)` for a dependent type name (the interned
  dependent type without qualifiers, and the §5.8 written location of
  its name), and `PatternNode::Decl(d)` for a using-declarator with a
  dependent qualifier in a class template (`using T::size;`, `using
  typename T::type;`: `d` is its `UnresolvedUsingValue` or
  `UnresolvedUsingTypename` member), for a friend function
  template specialization with dependent arguments or type (`friend
  void f<>(T);`: `d` is its `FriendDecl`, WP-3008), and
  `PatternNode::Oper(e, slot)`
  for the operator token of a dependent operator expression `e` (§18.13.6;
  slot 1 is a binary fold's second token, else 0), apart from
  `Expr(e)` because a dependent `t->m` is the node of both `->` and
  `m`, and `PatternNode::Template(n, loc)` for a dependent template name
  `n` (`nns::template name`, interned) written as a template template
  argument or a template template parameter's default (`Def<T::template
  Z>`, `template <class> class Tm = T::template Z`; WP-3919), at its
  name's location, which is also recorded as its written location
  (`WrittenKey::Template(n)`, §5.8's map for a template name).
- **Expressions.** `Substituter::expr` and `Substituter::callee` look
  the pattern node up after each rebuild. The rebuilt node's target
  (`written_target`, §18.4) gives the row: a declaration, a concept or a
  type at once; an overload set when overload resolution picks (the
  stage-1 funnels `resolve_written_ref`/`retarget_written_ref`, and
  for an overloaded member call's failure the member call's own); a
  node still dependent (a generic lambda's body, a member template
  substituted with the outer arguments only) becomes a further pattern
  node of the same entry. Whether a rebuilt overload set is still
  dependent is decided by its call, not by the context: in a context
  that is itself a pattern (a constraint, which satisfaction substitutes
  with the template as context; a generic lambda's body, which the
  enclosing instantiation rebuilds) the set is noted as a further node
  and also awaits resolution (`defer_spec`). A call whose arguments are
  no longer dependent resolves it, by ordinary or by argument-dependent
  lookup, which records the row and drops the node
  (`forget_pattern_node`); a call that stays dependent keeps the node
  (`act_on_call`, `written_spec_call_dependent`), and so does a set that
  is not called (WP-3584). A rebuild that fails reports per §18.9.3.
- **Qualifiers.** After a qualified name's row, the dependent
  components of the entry's qualifier chain are paired from the right
  with the substituted nested-name-specifier's components, and each
  gets a row naming its class or namespace (`T::inner::value`: `inner`
  names `A::inner`). A component still dependent is left to a later
  instantiation. A pointer-to-member declarator's class type
  (`int T::X::*`) uses its terminal qualifier's written location and
  links that qualifier's `Nns` entry to the class type's pattern node.
  Substitution of the class type records the lookup through that entry,
  including in a key scope or as a miss under the ordinary failure rules.
- **Types.** `Substituter::ty_node`'s `DependentName` branch (a
  `typename T::x`, a dependent class template name used as a
  placeholder) and its `DependentTemplateSpecialization` branch
  (`T::template rebind<U>`: the member template) record what the name
  found, with `found` for a specialization of a found template. An
  alias template's aliased type is substituted without §5.8 locations
  (diagnostics point at the alias's `using`); its pattern node is found
  at the written occurrence of the type nearest to that point. A type
  whose qualifier is still dependent after the substitution (a generic
  lambda's body rebuilt by the enclosing template's instantiation:
  `typename U::type`, `typename Pair<T, U>::type`,
  `U::template rebind<T>`; a member template's head substituted by its
  class's instantiation: `typename T::X` with `T` the member template's
  redeclared parameter) is rebuilt as a new dependent type. The rebuilt
  type is written where the pattern's type was: the substitution adds
  the pattern type's occurrence to the rebuilt type's §5.8 locations
  (`rebuilt_still_dependent`, whether or not recording is on, so a
  diagnostic in the later substitution points at the name as written, as
  clang's does), and the rebuilt type at that occurrence becomes a
  further pattern node of the same entry (`note_spec_still_dependent`).
  The instantiation that resolves it (the call operator specialization;
  the member template specialization, which substitutes its head with
  an anchor of its own: the use for a non-type parameter's type, the
  default argument's location for a default) finds the occurrence
  nearest its anchor as for any dependent type, and records the row
  keyed as §18.9.2 says (WP-3919: before, the rebuilt node was keyed by
  the class instantiation's anchor, which the member template
  specialization's anchor never matched, and its rows were lost).
- **Template names** (WP-3919). `Substituter::template_name` resolves a
  dependent template name `nns::template name` to the member template
  `d` of the substituted qualifier's class and records the row on its
  entry, `PatternNode::Template(n, loc)` at the occurrence nearest the
  anchor (as for a type), with `d`, the shadow lookup found it through,
  the naming class, and rows for its qualifier's dependent components
  (`note_spec_template_name`). One still dependent (a member template's
  template template parameter default `T::template Z` substituted by its
  class's instantiation) is rebuilt with the substituted qualifier and
  written where the pattern's was, its node standing for the same entry
  (`rebuilt_template_name`), so the member template specialization
  resolves it; a pack expansion `Ts::template Z...` gets a row per
  element. Keys as §18.9.2 says: `TT<int>::I` for a member class
  template's default, `TT2<int>::g<n::S, n::S::Z>` for a member function
  template's.
- **Further nodes.** A rebuild that leaves a node still dependent adds a
  further pattern node of the same entry only when the rebuilt node
  differs from the one substituted. A member template's signature and
  body therefore add none: the class's instantiation substitutes its
  declaration with the outer arguments, which gives a name that depends
  on the member template's own parameters back as the same node (no
  node, no row; a name that resolves gets the class specialization's
  row, §18.9.2), and the member template specialization substitutes the
  pattern's declaration (§18.9.2, `Box<A>::conv<B>`). A generic lambda's
  body, which the enclosing instantiation rebuilds, adds a further node
  for each rebuilt node that stays dependent, and records a row for each
  that resolves, whether by ordinary lookup or by argument-dependent
  lookup (`f(t)` with `t` of the enclosing template's parameter type).
  No further node is added for:
  - a rebuild that resolves: it records a row (an overload set, in any
    context, once its call resolves it; see "Expressions");
  - a rebuild that returns the pattern node unchanged (the class's
    instantiation over a member template);
  - a rebuild that fails (§18.9.3);
  - an entry that is not `DEPENDENT` (resolved at the definition);
  - anything while recording is off or pattern nodes are suspended
    (`no_nodes`, §18.8);
  - a type other than through `ty_node`'s `DependentName` and
    `DependentTemplateSpecialization` branches
    (`note_spec_still_dependent`, see "Types");
  - an operator token: `PatternNode::Oper` nodes are noted by the
    operator sites (§18.13.6), not by this rule;
  - a node read from a module image: the importer registers it again
    (`bmi_image/refs.rs`), no rebuild is involved.
- **Argument-dependent lookup.** A dependent unqualified call's row gets
  §18.7.4's `how` and set from the facts `resolve_unresolved_call`
  reports, as the main table's call entries do.
- **One candidate.** A rebuilt call whose lookup found exactly one
  non-template function takes `resolve_unresolved_call`'s direct path,
  which checks the arguments only when `act_on_call` converts them. Its
  row waits until then (`SingleWrittenSpec`, parked by the direct path):
  arguments that convert make the row name the function, as overload
  resolution choosing it would; arguments that do not (the candidate is
  not viable, [over.match.viable]/4) leave the name unresolved, as a
  set of two with no viable function does: no row inside a SFINAE
  context or a constraint, an `UNRESOLVED` row with the
  argument-dependent set after an error (§18.9.3). A call that ends
  before its arguments are converted (a builtin's custom checking, an
  implicit member call) records the function when `act_on_call`
  returns. The other one-candidate paths are not calls (the address of
  a single function, `resolve_single_overload_candidate`) and resolve at
  once.
- **Using-declarations.** The class template specialization's
  instantiation redoes each dependent using-declarator
  (`member_using`, `member_using_typename`) and records its row keyed
  by the class template specialization (§18.9.2: a member's
  declaration): the entity is the one §18.4 gives the declarator
  written with the substituted qualifier, the first declaration it
  introduced (an inherited constructor for `using T::T;`), else the
  first qualified lookup finds; `found` is empty (the using-declaration
  is the declaration). A pack of declarators (`using Ts::operator()...;`)
  gets one row per element. The qualifier's dependent components get
  rows as for any qualified name. A declarator that fails with an error
  gets a row with no entity (§18.9.3); one whose substituted qualifier
  is still dependent (a local class of a generic lambda) makes its new
  `UnresolvedUsing*` member a further pattern node of the entry. The
  names the using-declaration introduces, used in the class's members:
  an expression already finds the instantiated using-declaration's
  shadow (`size()` → `V::size`, `found` the shadow `D<V>::size`); a
  type (`t x;` after `using typename T::t;`) is an `UnresolvedUsing`
  type the substituter replaces by the instantiated declaration's
  type, which records the row the same way (entity the shadow's target,
  `found` the shadow). Such a type has no §5.8 location (no diagnostic
  needs one), so the recording site notes the location of each
  occurrence while recording is on, and the substituter finds the
  occurrence by it as for a dependent name.
- **Friends.** The class template specialization's instantiation
  matches each dependent friend function template specialization
  (`friend_decl`, `instantiate_friend_spec`) and records its row keyed
  by the class template specialization (§18.9.2: a member's
  declaration): the entity is the specialization befriended, `found`
  its template (`Sema::note_written_spec_friend`, WP-3008). One that
  matches no template, with an error, gets a row with no entity
  (§18.9.3). The qualifier's dependent components (`friend void
  Q<T>::f<int>(int);`) get no rows.
- **Using-directives.** The parse-time site of an unresolved
  unqualified name (`UnresolvedLookupExpr`) that remembers its pattern
  node also remembers its candidates' directives (§18.9.1, the map
  `spec_udirs`, empty when off and when no using-directive is in
  scope); `push_written_spec` reads it for an `Unqualified` or `Both`
  row.
- **Constraints.** No site of its own: an atom's substitution and a
  requirement's rebuild are `Substituter::expr` and `ty_node` as
  anywhere, and `written_spec_key` gives them §18.9.2's constraint key.
  `attach_nttp_type_constraint` builds a constrained placeholder
  non-type parameter's immediately-declared constraint from the written
  `Auto` type (`view`, not `canonical_view`) so its dependent arguments
  keep their pattern-node `TypeId`s (WP-3743). A deduced placeholder
  whose type-constraint has dependent arguments (`C<typename T::X> auto
  v = 0;` in a function template's body, a function template's
  `C<typename T::X> auto` return type, a variable template declared
  `C<typename T::X> auto`, also under a declarator: `C<...> auto *p`) is
  deduced at instantiation ([dcl.type.auto.deduct]/2): the template's
  declared type holds the dependent `auto` (`Sema::dependent_auto`),
  which keeps the type-constraint's arguments as written
  (`written_placeholder_args`, not the canonical ones), so their
  substitution by the instantiation records each name's row, keyed by
  the instantiation (the function template specialization, the variable
  template specialization, §18.9.2; WP-3920). A lambda's constrained
  deduced trailing return type (`[](auto x) -> C<typename T::X> auto`,
  `[]() -> C<typename T::X> auto`, `decltype(auto)`) likewise reads the
  sugared prototype in `begin_lambda_body` (`sugared_proto`, matching
  `act_on_start_function_def`, WP-4146) so `dependent_auto` keeps the
  written placeholder constraint arguments and their pattern nodes. A
  generic lambda's constrained parameter (`[](C<typename T::X> auto p)`
  in a template) is an invented template parameter of its call operator,
  checked at a call per the constraint rule (§18.9.2).
- **Template-head types and deferred `explicit(expr)`.** A dependent
  non-type template parameter type substituted under
  `PriorArgSubstitution` (`nttp_arg_param_type`), a template-template
  parameter head's dependent non-type parameter type substituted during
  template-template argument matching (`ttp22_nttp_type`,
  `ttp_nttp_type`), and a function or deduction-guide template's
  deferred `explicit(expr)` (`finish_function_spec_explicit`) route
  through `Substituter::ty` / `Substituter::expr` as anywhere, keyed by
  `written_spec_key` / `set_spec_key` per §18.9.2 (WP-3743), except that
  for an active `PartialSpecDeduction`'s own template-template parameter
  head (`is_active_partial_deduction`), `ttp22_nttp_type` and
  `ttp_nttp_type` do not override `spec_key` and instead route rows into
  the owning `PartialMatch` key scope (§18.14.3, WP-4255).
- **Dependent field designators** (WP-4256). Dependent `RefRole::Designator`
  entries are looked up by their written identifier location via
  `WrittenRefs::designator_at(loc)` (registered at parse time by
  `defer_designator` and repopulated on BMI declaration-image import in
  `bmi_image/refs.rs` for imported `REF_DEPENDENT` `Designator` entries,
  without a `PatternNode` variant). During instantiation
  (`!inst.stack.is_empty()` and `key_scopes.image_builds == 0`),
  `init.rs` calls `resolve_written_designator` (`written_refs.rs`),
  which delegates to `note_written_spec_designator` (`written_specs.rs`)
  only when `direct` is true so an anonymous union/struct member path
  records only the innermost named `Field` (with `naming_class` set to
  its aggregate record): resolving in place during a
  current-instantiation rebuild (`resolve_written_ci_name`), else pushing
  a `SpecRef` and/or keyed `SubstRef` row via `push_written_spec`.
  Designator lookup and aggregate failures in `init.rs` call
  `note_written_spec_designators_failed` /
  `note_written_spec_init_list_designators_failed`, which poison any
  active key scope under SFINAE (recording no `SpecRef` row) and push an
  `(unresolved)` `SpecRef` row (plus key-scope poisoning) on hard
  non-SFINAE errors; a missing pattern entry notes a `SpecMiss` backstop
  when pattern nodes are recorded and either a field resolved or the
  context is non-SFINAE. Designated initializers left still dependent
  after substitution (`dependent_init_list_in` in `templ/actions.rs`,
  pending/dependent braced NTTP arguments in `templ/args.rs`) call
  `note_written_spec_designator_dependent` /
  `note_written_spec_init_list_expr_dependent` ->
  `note_keyed_designator_still_dependent` (`written_keys.rs`), pushing a
  `SUBST_DEPENDENT` keyed row when a key scope owns the lookup or
  marking `NotReached` via `key_scope_mark_empty_sweep` during an
  `EmptySweep`.

- **Misses** (WP-3919). Each covered recording site (§18.9.1
  "Completeness") notes a `SpecMiss { spec, at }` (`spec_misses()`,
  kept once) when it cannot place a concrete resolution in the ordinary
  row table and the substitution has no exemption, with pattern nodes
  recorded. A partial match with no ordinary row owner counts its miss
  only on its substitution key when one is available. A key for an alias
  or default argument may count the same miss in addition to its ordinary
  record. This includes a missing pattern node or the absence of a
  usable row key (WP-4192). `spec` is the
  specialization key the row would have had, or the nearest written template
  if there is none. When a written owner cannot be identified, `spec` is the
  translation unit, printed as `spec=(translation unit)` in the dump.
  This can be the source template of an instantiated member template.
  An implicit deduction guide's default argument uses its guide
  template as described in §18.9.2.
  `at` is the written occurrence (or the substitution's anchor if no
  occurrence is available). A translation-unit miss with neither
  takes the nearest frame's valid point of instantiation, if any.
  An overload set awaits concrete selection before its pending miss
  is recorded.
  The sites: `note_written_spec_node` for a dependent type it resolved
  (`PatternNode::Type`) and for a dependent template name
  (`PatternNode::Template`) whose written locations were recorded (one
  the substituter formed itself, a member template of the current
  instantiation, was never written as such and has no entry);
  `note_written_spec_using` for an `UnresolvedUsingValue` or
  `UnresolvedUsingTypename` pattern (a resolved using-declarator has no
  node by design), `at` its name; `dependent_tag_name` for a dependent
  elaborated-type-specifier, whether it names a class of its kind or
  not (its `PatternNode::Type`; the parser notes the friend form's node,
  `note_written_type_node`); `note_written_spec_friend` for a
  dependent friend specialization named by an identifier (an
  operator-function-id such as `operator+ <>` has no entry to miss), `at`
  its name. A failure inside a SFINAE context, which records nothing
  anyway (§18.9.3), is no miss, and neither is a `T::template X<U>`
  substituted as a qualifier component: its row is the qualifier
  entry's (role `nns`). The component and its enclosing
  nested-name-specifier share one substituted prefix when they represent
  the same written occurrence (WP-4470). Expression and operator
  recording sites (WP-3933) note misses by the same contract:
  `note_written_spec_expr` and `note_written_spec_failed` note a miss at
  the pattern expression's location when
  `pattern_entry(PatternNode::Expr(pattern))` is `None` for a dependent
  expression (`DependentScopeDeclRefExpr`, `CXXDependentScopeMemberExpr`,
  `UnresolvedMemberExpr`, non-synthetic non-variable-template
  `UnresolvedLookupExpr`, or overloaded `MemberExpr`; SFINAE failures,
  UDL suffixes, synthetic multi-argument `operator[]` lookups, and
  definition-resolved `DeclRefExpr` / non-overloaded `MemberExpr` nodes
  are excluded), and `note_written_spec_oper`, `note_written_spec_fold`,
  and `note_written_spec_fold_none` note a miss when
  `written_oper_entries(pattern)[0]` is `None` for a dependent operator
  candidate (`dependent_oper_candidates`), dependent `->` on an
  overloadable base, dependent `new`/`delete`, or type-dependent `[]`,
  `=`, `()` on overloadable operands/callees. Definition-resolved
  current-instantiation expressions (`this->m`, `R::m`, `C<T>::m`) are
  not `DEPENDENT` and do not note a miss; instead their main-table
  entry carries `REF_WOULD_BE_DEPENDENT` (§18.2, §18.9.1). Variable
  template and member variable template expressions also bind
  `PatternNode::Expr` to their definition-resolved entry so
  `note_written_spec_expr` recognizes them as resolved rather than
  missing.
  A dependent type's row lands on the occurrence of its name that the
  substitution stands for (spec/sema-templates.md §5.8's written
  scopes: a declaration's type, a return type, each parameter's type, a
  conversion function's type after `operator`, an enumeration's base
  after its name, a friend's type after `friend`, an alias template's
  aliased type after its `using`, a base-specifier, a constructor
  mem-initializer naming a dependent base (`resolve_written_mem_init`
  registers its `PatternNode::Type` and `mem_initializer_one` substitutes
  it under `WrittenScope::after(info.loc)`, WP-4147), a type requirement
  after its `typename`, a concept-id's arguments in order, and a type or
  qualifier written in an expression, from the expression's start to its
  end), so a type written twice (`typename T::X a = typename T::X{};`)
  gets a row at each place. The choice is checked, not trusted: an
  expression's scope with no occurrence of the type in its range gives
  no pattern node, a miss at the anchor; and an occurrence chosen by
  distance alone is a guess: it notes a miss at that occurrence and
  records **no** row (a row there may belong to another occurrence,
  and the table never holds a wrong row). With no scope applied, the
  choice is a guess when the dependent type or template name has more
  than one occurrence; with a scope applied, it is a guess when the
  occurrence lies outside the scope (on the wrong side of its bound),
  however many there are: the one occurrence of an out-of-line
  definition's type may be another declaration's. Dependent template
  names (`PatternNode::Template`, the `WrittenKey::Template` occurrences
  of `T::template Z`) are guessed and noted the same way as types
  (`written_refs/spec-redecl-template-names.cpp`). The
  guesses are a set of occurrences (`Substituter::written_guessed`,
  hashed): a guess adds its occurrence, a scoped choice of the same
  occurrence removes it, and the recording site takes it out as it
  notes the miss, so a guess is answered once and a stale one cannot
  turn a later scoped choice into a miss (WP-3919;
  `written_refs/inst-written-twice.cpp`, `spec-occurrence-scopes.cpp`).
  Types written through a macro have their expansion's location, which
  cannot tell two occurrences of one macro apart: those are guesses
  (`written_refs/spec-explicit-pch.cpp` exercises such misses through
  a PCH snapshot and an include).
  A miss is the fail-closed backstop of §18.9.1's completeness: a
  silent drop would let a client read "no rows" as "never substituted".
  Rejected deductions can also report these gaps (§18.9.3). A table restored
  from an unrecorded prefix
  (§18.10.3) may note misses for the prefix's templates, which the
  `unrecorded` line already flags. Misses are carried with the rows
  (§18.10): in a PCH snapshot as `WrittenRefsSection::spec_misses`, in
  a module image as `spec, loc` pairs (a miss of a specialization the
  image does not carry is left out: the importer makes its rows again).
  **Not covered yet.** Module declaration images drop repeated names in
  a function parameter type: an importer of
  `template<class U> void fp(P<U::Z,U::Z,U::Z>)` reads one of the three
  rows and notes no miss, where capsule replay keeps all three (WP-4378).

#### 18.9.5 The dump

After each entry's line (§18.6), its rows, sorted and without
duplicates (so the order of instantiation does not show):

```
<line>:<col>-<line>:<col>  <role>  '<spelling>' -> <entity>|(unresolved) [found=<decl>] spec=<specialization> [naming=<class>] [how=<how>] [udir=<ns>@<line>:<col>] [adl-ns=...] [adl-cls=...] [adl-enum=...]
```

The dump's first lines after the `unrecorded` lines (§18.10.3) are the
misses (§18.9.4), sorted (`<line>:<col>` as on a row's line, with a
file prefix outside the main file):

```
spec-miss  <line>:<col> spec=<specialization>
```

The positions, role and spelling are the entry's. `<entity>`, `found=`
and the `adl-` lists print as in §18.6 and §18.7.5, `udir=` as
§18.7.5's; `spec=` prints the
specialization's qualified name with its template arguments (a class or
variable template specialization's too: `Table<Cfg>`,
`scale_of<Feet>`) and `@<line>:<col>` of its location (the pattern's
declaration). `naming=` prints the row's `naming_class` in the same form
as `spec=`, **only when it differs from the semantic parent of `entity`**
(`Ast::first` of `entity`'s semantic `DeclContext`); a missing `naming=`
in the dump therefore means "the entity's own semantic parent class or
none", whereas the API (`SpecRef::naming_class`, `SubstRef::naming_class`)
always carries the value for every resolved `Member`/`Qualified` class
lookup (WP-3695). On these lines every specialization, in `<entity>`,
`found=`, `spec=` and `naming=` and in their scopes, prints its canonical
template arguments, each type scoped as a canonical type prints
(`measure<lib::Item>`, not `measure<Alias>` or `measure<Item>` as some
use first wrote it; `DiagNames::canonical_args`): a specialization's
own arguments as first written are the first use's, which the order of
instantiation decides. The main table's lines keep the arguments as
written. `how=` appears when it differs from the default §18.7.5
derives from the row (no entity, its `MEMBER` flag, the entry's
qualifier). The lines are path-free as §18.6's are.

#### 18.9.6 Cost

Off, every recording site is one test of the empty pattern-node map
(an expression rebuild also skips reading the error count) and nothing
is allocated. On, the cost is the pattern-node map (one slot per
dependent entry), the rows and the de-duplication index. Measured on
aarch64 with the harness profile, interleaved rounds (base = WP-1932):

- `<bits/stdc++.h>` `-fsyntax-only`: off, the tracked memory totals are
  byte-identical to the base (42 945 192 bytes live) and peak RSS is
  91.8 MB for both; time, seven rounds, minimum 0.71 s for both, median
  0.83 s against 0.76 s on a loaded host (an earlier quiet run: 0.75 s
  against 0.78 s): within noise. On: 11 000 rows; the table grows from
  6 038 096 to 7 679 544 bytes live (+1 641 448, 149 bytes per row with
  the pattern-node map and the index), peak RSS from 153 MB to 160 MB.
- The same with a few instantiations of `vector`, `map`, `string`,
  `sort`, `unique_ptr`, `function`, `optional`, `variant` and a
  `views::filter` pipeline: 12 723 rows, +1 793 840 bytes live (141
  bytes per row), peak RSS 156 MB to 164 MB.

On, the main table's dump is identical to the base's once the `spec=`
lines are removed: stage 4 adds no main-table entry and changes none.

WP-2220 (base = WP-1934; the same TU, debug builds, seven interleaved
rounds on a host loaded by other builds, load average about 9): off,
the tracked memory totals are byte-identical to the base (42 945 192
bytes live) and peak RSS is 107 MB for both; time, minimum 9.44 s
against 10.97 s, median 12.0 s against 16.7 s: within the host's
noise. On: 11 829 rows against 11 000 (+829: the using-declarations,
constraints and still-dependent types now recorded), the table from
7 679 544 to 8 356 484 bytes live (+676 940, of which the 4-byte
`udir` is 47 316; the rest the new rows, their pattern nodes and the
using-directive map), peak RSS 115 MB to 116 MB. The main table's dump
(209 861 lines without the `spec=` lines) is identical to the base's.
The 29 `bench/oven` entries' `-fconstexpr-report` counters (all but
`wall_us`) are identical.

#### 18.9.7 Tests

`crates/kiln_ast/src/written_refs.rs` (the row is 32 bytes, off records
no pattern node, a forgotten pattern node is only its own entry's, a
row is kept once and an update that duplicates
another merges into it, a SFINAE drop removes one specialization's rows
only, truncation drops the rows and pattern nodes of the entries it
drops), `crates/kiln_parse/tests/written_refs.rs` (rename by table:
`specs_naming` finds both instantiated uses of a member `size` and not
the other class's; the rows with the uses swapped, compared sorted;
`template_head_and_guide_explicit_spec_refs` and
`sugared_nttp_placeholder_constraint_enforced_and_recorded` for WP-3743;
`member_template_head_and_placeholder_rows_are_complete` for WP-3919
and WP-3920;
`explicit_bool_spec_refs_and_alias_guide_link` and
`alias_guide_explicit_bool_inside_fn_template_spec` for WP-3794;
`lambda_requires_and_enclosing_dependent_names` and
`generic_lambda_conversion_checks_trailing_requires` for WP-3718;
`would_be_dependent_positive_and_negative_pairs` and
`expression_spec_miss_backstop_catches_missing_pattern_nodes` for WP-3933),
`crates/kiln_driver/tests/written_refs_carry.rs`
(`template_head_and_guide_explicit_round_trip_through_pch`,
`template_head_and_guide_explicit_round_trip_through_module_image`,
`explicit_bool_guides_and_specs_round_trip_through_pch`,
`explicit_bool_guides_and_specs_round_trip_through_module_image`,
`lambda_requires_and_enclosing_round_trip_through_pch`,
`lambda_requires_and_enclosing_round_trip_through_module_image`,
`would_be_dependent_and_expr_spec_misses_round_trip_through_pch`,
`would_be_dependent_and_expr_spec_misses_round_trip_through_module_image`),
and `tests/conformance/written_refs/inst-*.cpp`, one per family: a
member call on a dependent object (`inst-member-call`), dependent
qualified names and their qualifier components (`inst-qualified`),
`typename`/`template` names (`inst-typename`), an unqualified dependent
call with argument-dependent lookup and its set (`inst-adl`), `this->`
and a dependent base's members (`inst-this-base`), one name resolved to
two entities (`inst-two-entities`), default arguments and a default
member initializer in two specializations (`inst-default-arg`), a
generic lambda (`inst-generic-lambda`), variable and alias templates
(`inst-var-template`), explicit instantiation (`inst-explicit`), a
member template of a class template (`inst-nested`), a substitution
failure (`inst-sfinae`), an instantiation error (`inst-error`),
function template default template arguments used by deduction, with
several candidates, carried by a precompiled header and a module
image (`inst-default-targ`, `inst-default-targ-pch`,
`inst-default-targ-module-*`), template-head entries (NTTP type, NTTP
placeholder type-constraint, TTP head NTTP type) and deferred
`explicit(expr)` on deduction guide and constructor templates
(`inst-template-head`, WP-3743; `inst-explicit-bool`, WP-3794),
member template heads (a non-type parameter's dependent type, a
`T::template Z<int>` type and a default type argument in member
function, class, alias and variable templates; the three reduced
repros; unused controls; two levels; a partial specialization's member
template; two specializations of one member class template resolving
its default differently, two rows under one key; carried by a
precompiled header:
`inst-member-template-head`, `inst-member-template-head-pch`,
`inst-member-template-head-pch-include`, WP-3919), dependent template
names as template template arguments and defaults (a class member, a
function body, member class and function templates' defaults, a
template's own default, two levels, a pack expansion, unused controls;
carried by a module image: `inst-template-template-arg`,
`inst-template-template-arg-module-image`,
`inst-template-template-arg-module-replay`, WP-3919), dependent names
in alias template and concept heads (`inst-alias-concept-head`) and in
generic lambda heads in a function template, a class template, a local
class, a nested lambda, a variable template's initializer and no
template (`inst-lambda-head`; both also through a PCH and a module
image, WP-3919), deduced placeholders
with a dependent type-constraint (a body variable, a return type, a
variable template, under a pointer declarator, a generic lambda's
parameter, used and unused: `inst-placeholder-constraint`, WP-3920), a dependent call with one candidate, viable or not, in a constraint, a deduction and a body
(`inst-adl-single`, `inst-adl-single-error`),
using-directives at file, namespace and block scope, with
argument-dependent lookup and both (`inst-udir`), dependent types a
generic lambda's body rebuilds still dependent (`inst-rebuilt`),
using-declarations with a dependent qualifier and the names they
introduce (`inst-using`), names in constraints and requires-expressions,
with a satisfaction-cache hit (`inst-constraint`), an unqualified call
found by argument-dependent lookup in a requires-clause, a nested
requirement and a constraint checked with a definition
(`inst-adl-constraint`) and in a generic lambda, resolved by the
enclosing instantiation or still dependent (`inst-adl-generic-lambda`),
lambda template-head and trailing requires-clauses (both in a template
and outside one, including conversion to function pointer and repeated
trailing return types) and enclosing-dependent names in called and
uncalled generic lambdas, nested lambdas, and class template members
including default arguments and default member initializers
(`lambda-requires-and-enclosing`, plus `expr.prim.lambda/ast-generic-requires-implicit.cpp`,
`expr.prim.lambda/conversion-generic-requires-errors.cpp`, and
`expr.prim.lambda/conversion-generic-requires-param-run.cpp`, WP-3718),
a template candidate never deduced beside a perfect non-template match
and one deduced beside an imperfect one (`inst-deferred-candidate`), an
alias specialization reused after a better candidate is declared
(`inst-alias-first-use`, compared with GCC), and the
order of instantiation swapped (`inst-order-a`, `inst-order-b`, whose
goldens differ only in the lines of `run`), also with the
specializations first named through an alias in one and through the
class in the other (`inst-spelling-a`, `inst-spelling-b`). The stage-1 to stage-3
goldens with instantiated templates (`dependent`, `example`,
`qualifiers`, `type-combined`) gain their rows.

### 18.10 Stage 5: carriage in PCH snapshots and module images (WP-1934)

A tooling client indexes a translation unit as it is built: with a
precompiled header, or importing modules. Stage 5 makes the table the
same in those builds as in the one that reads every source as text.
The driver's `-fkiln-written-refs` turns recording on without the dump
(spec/driver.md); a PCH or a module file must be built with it for its
names to be carried.

#### 18.10.1 PCH snapshots

- **Written.** `Sema`'s snapshot root (`kiln_sema::snap`) writes, right
  after the AST, one length-prefixed section (`Ast::put_written_refs`):
  with recording on, the table's state as a `WrittenRefsSection`
  (`kiln_ast::written_refs`, its own `Snap` schema folded into
  `Sema`'s): the entries; the pending overload patches; the provenance
  side rows (using-directive, argument-dependent set); the interned sets;
  the directive cache; the deferred designators; the per-specialization
  rows, dropped rows included so every `SpecRefId` stays; the pattern
  nodes and their candidates' using-directives (§18.9.1); the unrecorded rows (§18.10.3); the leads (§18.11.2); the found sets, their
  elements and the (entry, set) rows (§18.12.6); the declarator groups of
  the shared entries (`groups`, `group_decls`, §18.3.1, WP-3144); the
  substitution keys, their rows and their roots (one span per key and
  the slots) and the expanded nodes (§18.14.5, WP-3540, WP-3541): a key
  is carried with its rows and its root, or not at all; the token-less
  selections (§18.15, WP-3706); and the friend template-head written-ref
  ranges (`friend_head_refs`: sorted `(TemplateParamListId, start, len)`,
  §23.4, WP-3782, PCH `FORMAT_VERSION` 208); and the operator search
  records and their rows (`search_pool`, `search_rows`,
  `spec_search_rows`, §18.13.10, WP-3849, PCH `FORMAT_VERSION` 213);
  and the misses (`spec_misses`, §18.9.4, WP-3919, PCH
  `FORMAT_VERSION` 229); and `WrittenRef::extra_flags`
  (`REF_WOULD_BE_DEPENDENT`, §18.2, §18.9.1, WP-3933, PCH
  `FORMAT_VERSION` 236, validated against `REF_EXTRA_MASK` and rejecting
  entries that combine `REF_WOULD_BE_DEPENDENT` with `REF_DEPENDENT` or
  lack an entity on restore); and `proto_param_owners` (sorted
  `(DeclId, DeclId)` links from function-prototype `ParmVar`s to their
  canonical non-`ParmVar`, non-scope text-owning declarations, §18.3.2,
  WP-4702, PCH `FORMAT_VERSION` 265, validated for strict ordering,
  `ParmVar` key kind, and non-`ParmVar`/non-scope owner kind on restore). Maps are
  written as their entries sorted by key, so the bytes do not depend on
  hashing.
  **Rebuilt** on read: the set index, the found-set index and the row
  de-duplication index, from the sets and the live rows. **Transient**: the scratch of one
  declaration or one instantiation (`inst_target`, `spec_pending`,
  `spec_last`, `spec_watch`, `spec_key`), empty at the end of a prefix.
- **Validated** on read (an `Invalid` error, never a panic): every
  entry, row and set id in range, every qualifier before the entry it
  qualifies, the leads sorted and each `::` on a globally qualified
  entry, the groups sorted by first declaration, of two or more each,
  and every `GROUP` entry's `enclosing` a group's first, no set interned twice, no live row kept twice, and the
  section's typed ids within the restored AST's arenas
  (`Ast::check_ids`).
- **Restored, recording on.** The restored table continues the
  prefix's: the prefix's entries keep their ids and the main file's
  are appended after them; a pattern of the prefix instantiated by the
  main file gives its per-specialization rows through the carried
  pattern nodes, as without the PCH. The dump equals the dump of the
  same main file compiled with the header as an `-include` (positions
  in the header print with its base name either way). What may differ
  is not printed: `DeclId`s, `SpecRefId`s and the order of
  per-specialization rows (the dump sorts them, §18.9.5). Clients
  that keep ids across builds must key by position, as for any two
  builds.
- **Restored, recording off.** The section is skipped by its length,
  undecoded and unallocated; the table is off and empty.
- **Identity.** `-fkiln-written-refs` and `-fkiln-dump-written-refs`
  are outside the PCH identity (spec/pch.md): a PCH made either way
  serves a compile made either way, and what the consumer sees follows
  §18.10.3.

#### 18.10.2 Module images

- **Written.** When the module unit is compiled with the table on, the
  image's last section, `refs` (spec/modules.md §11.11 "Written
  references"), carries the entries of the names written in the unit's
  own sources after its preamble, their provenance, the
  per-specialization rows of its carried specializations, the
  pattern nodes of its dependent entries and their found sets
  (§18.12.6), and, with keys on, the substitution keys with their rows
  and roots (§18.14.5): a key is carried with its rows and its root, or
  not at all (left out and counted), the token-less selections (§18.15),
  and the friend template-head written-ref ranges (`friend_head_refs`:
  sorted `[friend_rec, head_idx, start, len]` for carried `Friend`
  declarations whose own heads have recorded refs, §23.4, WP-3782, BMI
  `IMAGE_VERSION` 116), the operator search records with their
  entry and row lists (§18.13.10, WP-3849, `IMAGE_VERSION` 117), and
  the misses of its carried specializations (§18.9.4, WP-3919,
  `IMAGE_VERSION` 125), plus `WrittenRef::extra_flags`
  (`REF_WOULD_BE_DEPENDENT`, §18.2, §18.9.1, WP-3933, `IMAGE_VERSION`
  130, validated against `REF_EXTRA_MASK` and rejecting entries that
  combine `REF_WOULD_BE_DEPENDENT` with `REF_DEPENDENT` or lack an
  entity on import), and `proto_params` (carried function-prototype
  `ParmVar`s with their canonical non-`ParmVar`, non-scope text owners,
  referenced via the `PROTO_PARAM` declaration word tag, §18.3.2, WP-4702,
  `IMAGE_VERSION` 170, validated on import). The
  preamble's names (the
  module declaration, the imports, and with them the names the imported
  units' replays recorded) are not carried: the importer replays the
  preamble (spec/modules.md §11.11 "Imports and re-exports") and
  records them by parsing, as it does for any source it reads. A name
  whose declaration (entity, found, enclosing, using-directive, a set's
  member, a found set's element), location, qualifier or pattern node the image cannot carry
  fails the image, and the importer replays the unit: correctness
  first. A per-specialization row whose specialization or entity is
  not a record is left out (the importer makes the row again when it
  instantiates that specialization). A unit whose own table has
  unrecorded rows (§18.10.3) fails the image too.
- **Imported, recording on: merged.** The importer appends the unit's
  entries to its own main table when it builds the unit's records, in
  the unit's recording order, mapped to the importer's declarations and
  locations (the module's files are in the importer's source manager,
  spec/modules.md "File table"). The table is merged, not kept per
  module, because a replay of the unit already records its names in the
  importer's table by parsing them (stages 1 to 4): merging makes the
  table, and the dump, the same whichever way the unit is imported
  (`module-image.cpp` and `module-replay.cpp` share one golden), and
  the importer's per-specialization rows for the unit's templates key
  to the merged pattern entries. A client reaches the unit's names by
  their files: an entry whose `range` is in one of the module's files.
  Rows the importer makes when it instantiates the unit's templates are
  the importer's (they are its instantiations), recorded as after a
  replay.
- **Imported, recording off.** The section is skipped by its length,
  undecoded (`decode_with(.., false)`).
- **Module cache.** The driver's implicit module builds
  (`module_cache.rs`) record when the compile that needs them does, and
  their cache key names `written-refs`, so a cached build without the
  table is not used by one that records.

#### 18.10.3 What was not recorded

A source whose names could have been carried but were not is listed by
`WrittenRefs::unrecorded()`, never left as a silent gap:

- `Unrecorded::Prefix { files }`: the snapshot was made with recording
  off and the consumer records; `files` is `SourceManager::file_count()`
  at snapshot time (every file loaded by the prefix has `id < files`;
  an identify-only `FileId` created by a prefix `#embed` or skipped-inclusion
  probe also has `id < files` and promotes in place if the consumer later
  `#include`s it, in which case its consumer-side references are recorded).
  The restored table starts empty.
- `Unrecorded::Module { module, files }`: the unit `module` (its key)
  was built from an image made with recording off; `files` are its
  files in the importer's source manager.

The dump prints each row first, `unrecorded  precompiled prefix (<n>
files)` and `unrecorded  module <key> (<main file's base name>, <n>
files)`. A table with an unrecorded row is still carried by a later
snapshot (the rows with it); a module unit with one fails its image.
The substitution keys' own gaps (`PrefixKeys`, `ModuleKeys`,
`ModuleKeysLeftOut`, §18.14.5) are listed the same way and do not fail
an image.

#### 18.10.4 Cost

Off, nothing is recorded and nothing new runs: the snapshot is the
one a compiler without the table writes plus one byte (the section's
LEB128 length, 0), and the image is that plus one `u32` 0 (a PCH file
also stores its options as text, which gained the line of the new
`written_refs` option). Their
format versions are bumped (PCH `FORMAT_VERSION` 144, image
`IMAGE_VERSION` 77; 145 and 78 for WP-2220's per-specialization
using-directives; 147 and 80 for WP-2326's leads, §18.11.2; 161 and
87 for WP-2828's specifier leads; 164 and 88 for WP-2820's operator
entries, §18.13.8). A restore or import that does not record reads
the length and skips the section. Measured in §18.10.6.

#### 18.10.5 Tests

`crates/kiln_ast/src/written_refs_carry.rs` (off writes one byte and a
reader that does not record skips the section; an empty section read
with recording on is a prefix gap; a qualifier after its entry is
rejected; `friend_head_refs_round_trip_and_validate` for WP-3782), `crates/kiln_sema/src/snap.rs` (the table off adds one byte
after the AST's own encoding, on leaves that encoding unchanged),
`crates/kiln_sema/src/bmi_image/refs.rs` (the section round trips; off
it is one empty word after the image without it; skipped undecoded;
every validation), `crates/kiln_driver/tests/written_refs_carry.rs`
(every compiling file of `tests/conformance/written_refs/` split at a
top-level boundary, its first part precompiled: the dump through the
restored snapshot equals the dump with the part as an `-include`; a
recorded snapshot used by a compile that does not record; a module
compiled without the table is unrecorded, with it merged, and skipped by
an importer that does not record), `crates/kiln_parse/tests/written_refs.rs`
(rename by table across a restored prefix and the main file), and
`tests/conformance/written_refs/`: `pch.cpp` (through a PCH) and
`pch-include.cpp` (the header as text) share `pch.refs`; `pch-off.cpp`
(a PCH made without the table: the gap line); `module-image.cpp` and
`module-replay.cpp` share `module.refs`.

#### 18.10.6 Measurements (WP-1934)

Debug builds of the base (WP-1933) and of this stage, on an aarch64
Linux host, GCC 14's libstdc++, `-std=c++26 -fsyntax-only`, five runs
each interleaved (minimum / median seconds, peak RSS):

| compile | base | stage 5, off | stage 5, on |
|---|---|---|---|
| `#include <bits/stdc++.h>` and `main` | 9.96 / 10.75 s, 105 MiB | 9.67 / 10.81 s, 102 MiB | 9.93 / 11.56 s, 113 MiB |
| the same `main` with `-include-pch` of the header | 1.99 / 2.32 s, 99 MiB | 1.82 / 2.22 s, 99 MiB | 1.97 / 2.35 s, 107 MiB |

Off is within noise of the base, with and without the PCH. The PCH of
`<bits/stdc++.h>` is 37,579,848 bytes at the base and 37,579,874 off
(the section's byte and the 25-byte option line); with the table on it
is 43,840,681 (+16.7%), and restoring it with recording on costs about
8 MiB of peak RSS. The dump of the TU (220,970 lines: entries and
per-specialization rows) is the same through the PCH as with the header
included as text. The image of `Inputs/refs_mod.cppm` is 25,711 bytes
at the base, 25,715 off and 26,484 on. The 29 `bench/oven` entries'
`-fconstexpr-report` counters (all but `wall_us`) are identical between
the base and this stage.

### 18.11 The join and the leading `::` (WP-2326)

#### 18.11.1 The join with expressions

A client holding an expression (a cross-referencer walking the AST, a
tool that reports on a call) finds the entry of its name by location.

- **Rule.** For every `DeclRefExpr` and `MemberExpr` `e` built from an
  id-expression or a class member access's member name that the parser
  consumed, outside the exceptions below, exactly one entry `id` of
  role `expr`, `member` or `template` has
  `WrittenRefs::name_lo(id) == ast.exprs.get(e).loc()`, and its
  `entity` is `ast.exprs.decl(e)`. `name_lo(id)` is `range.lo`, except
  for a destructor name, where it is the `~` (`tilde(id)`, §18.11.2),
  and for a name whose range was mapped into one location space, where
  it is the expression's location (`expr_lo(id)`, §18.2.1).
  `ExprNode::loc()` is the one location either expression kind stores:
  the name's, never the qualifier's or the object expression's. A name
  sema resolves once more after recording it follows: a function
  template-id resolved early from its explicit arguments and again
  against its target ([over.over]/1, `retarget_template_id`) has its
  entry re-pointed to the specialization the target deduces
  (`WrittenRefs::repoint`, which looks back over the last 4,096
  entries; before WP-2326 the entry kept the early one).
- **Where the location is**, for each way of writing the name:

| written | expression | `loc()` | the entry |
|---|---|---|---|
| `f`, `x` | `DeclRefExpr` | the identifier | `expr` |
| `N::f`, `::N::f` | `DeclRefExpr` | `f`, the last component | `expr`; its `qualifier` links the `nns` entries of `N` (and the `::`, §18.11.2); `qualified_lo(id)` is where the whole name begins |
| `f<int>`, `N::f<int>` | `DeclRefExpr` | `f`, the template name | `expr`, the specialization, `found` the template |
| `operator==`, `N::operator==` | `DeclRefExpr` | the `operator` keyword | `expr`, its range over every token of the operator-function-id |
| `a.operator==`, `a.operator int` | `MemberExpr` | the `operator` keyword | `member`, its range over the operator- or conversion-function-id |
| `a.m`, `p->m`, `p->N::m` | `MemberExpr` | the member name | `member` |
| `a.~T`, `p->N::~T` | `MemberExpr` | the `~` | `member` naming the destructor, `range` `T`, `tilde` the `~` |
| `a.template f<int>`, `p->template f<int>` | `MemberExpr` | `f` | `template` (the member template's specialization, `found` the template) |

- **Exceptions**: expressions with no name token of their own, which
  no entry joins (`implicit_name` in the test lists the same classes):
  1. an expression of an instantiation, of a member of a class template
     specialization the compiler instantiated, or a default argument or
     default member initializer used at a call or a construction (the
     children of `CXXDefaultArgExpr` and `CXXDefaultInitExpr`), a default
     argument inherited by an explicit specialization of a function
     template or of a member of an instantiated class, the elements of
     an expanded expansion statement (`template for`, one
     instantiation of its body per element; its pattern is joined), or
     the body of a defaulted function (`= default`, synthesized): their
     names are the pattern's, joined there, and a specialization's
     resolutions are its per-specialization rows (§18.9);
  2. a reference to a declaration with no name or an implicit one: an
     anonymous union's member reached through its implicit field, a
     structured binding's hidden variable and the member access on it,
     a range-for's `__range`, `__begin` and `__end`;
  3. a condition variable's value (`if (auto t = e)`), which is at the
     variable's own name: a declaration, not a reference;
  4. an operator use's callee (`a + b`, `f(x)` calling `operator()`,
     `a = b`, `a[i]`), whose `loc()` is the operator token: it joins its
     `operator` entries by the operator join (§18.13.7), not by this
     rule;
  5. a reference sema built at a token that does not spell the name:
     the conversion
     function an implicit user-defined conversion calls (a `MemberExpr`
     at its operand, `int i = s;` puts it at `s`, or a `DeclRefExpr`
     for an explicit-object conversion function), a
     tuple-like structured binding's `get` (at the binding), a
     coroutine's `await_ready`, `await_suspend`, `await_resume` and
     promise calls (at `co_await`, `co_yield`, `co_return` or the
     function's body);
  6. an implicit capture's initializer (a capture-default's).

  A user-defined literal's literal operator (`1_km`), whose callee
  `DeclRefExpr` is at the ud-suffix, joins its `ud-suffix` entry by the
  rule (role `ud-suffix` instead of the three above; §18.13.4).

  One class joins by location with a different entity: a member access
  in a template pattern naming an overload set (type `OVERLOAD`) has
  the set's first member as its declaration while its entry names
  nothing and is `DEPENDENT` (or `UNRESOLVED`): the set is resolved per
  specialization (§18.9).
- **No expression-to-entry map.** A cold `ExprId → WrittenRefId` map
  would cost a hash-map slot per name expression (8 bytes of key and
  value at the map's load factor, about 10 to 18 bytes, a half of the
  28-byte entry again) and the overload-resolution and member-access
  funnels would have to hand the parser the expression they finally
  build (an overloaded name's expression is rebuilt after resolution,
  §18.4). The location rule makes the map unnecessary: a client indexes
  the entries by `name_lo` in one pass, or looks one name up by
  location in the table sorted by `range`. The rule holds either way.
- **Test.** `every_name_expression_joins_its_entry`
  (`crates/kiln_parse/tests/written_refs_accounting.rs`) parses every
  file of `tests/conformance/written_refs/` and the directories §18.8
  pins, walks the AST as the dump does (`kiln_ast::dump::for_each_written_expr`,
  which leaves instantiations out), and checks the rule for every
  `DeclRefExpr` and `MemberExpr` spelled in the main file: 790 files, 6,240 name expressions, no
  mismatch. Over all of `tests/conformance/` (3,467 files that compile,
  56,989 name expressions) it finds none either (WP-2326; the
  exceptions above and the template-id retarget came from that run).
  `every_name_expression_joins_its_entry_in_a_directory` (ignored) runs
  it on the `.cpp` files of `KILN_REFS_DIR` and fails on a mismatch with
  `KILN_REFS_STRICT` set. `tests/conformance/written_refs/join.cpp` has
  one of each row of the table above.

#### 18.11.2 The leading `::`, the `~` and the specifier

`RefLead { entry, colon, tilde, spec, close, langle, rangle, expr, spec_namespace }`
(36 bytes) gives the tokens of an entry's name outside its `range`: the
leading `::` of a name whose `qualifier` is `GLOBAL`, the `~` of a
destructor name (an expression, a pseudo-destructor's type name, or a
destructor's declarator-id), the first token of the specifier before a
name whose `qualifier` is `SPECIFIER` (WP-2828), the closing `]` or `)`
of a subscript or call `operator` entry (§18.13.2, WP-2820), and the
`<` and `>` of the template argument list after a friend function
template specialization's name (WP-3008), and the location of the
name's expression when `range` was mapped into one location space and
starts elsewhere (`expr`, §18.2.1, WP-3866), each `Loc::INVALID` when
absent. `spec_namespace` also records the resolved namespace of a splice
specifier (§18.16.4, WP-4142). A cold side table, sorted by entry,
holds a row only for entries with this information.

- `global_colon(id)`: the `::` of entry `id`, whose qualifier is
  `GLOBAL` (the first component of `::a::b`, or `f` of `::f`);
- `tilde(id)`: the `~` of a destructor name;
- `close(id)`: the `]` or `)` of an `operator` entry at a `[` or `(`;
- `specifier_lo(id)`: the first token of the specifier before entry
  `id`, whose qualifier is `SPECIFIER`: the `decltype` keyword of
  `decltype(s)::m`, the `[:` of `[: r :]::m` and of
  `typename [: r :]<A>::m`, the `template` of `template [: r :]<A>::m`;
- `specifier_namespace(id)`: the namespace named by a resolved splice
  specifier before `id`;
- `template_args(id)`: the `<` and `>` after entry `id`, a friend
  function template specialization's name (`friend void f<>(T);`), both
  or neither; a dependent friend's match waits for each specialization,
  and its declaration keeps no other record of where its arguments were
  written (clang's `DependentFunctionTemplateSpecializationInfo` keeps
  `TemplateArgumentsAsWritten`); the arguments' names are their own
  entries. Other template-ids keep theirs in the expression or type
  they built. Carried in snapshots and images with the other lead
  tokens (PCH `FORMAT_VERSION` 167, `IMAGE_VERSION` 90);
- `name_lo(id)`: the `~` or `range.lo`, the join location (§18.11.1);
- `qualified_lo(id)`: where the qualified name ending in `id` begins,
  following `qualifier` to the first component: its `::`, its
  specifier's first token, else its `range.lo`; for
  `decltype(s)::N::k` that is the `decltype`, for `Ts...[0]::v` the
  pack's name;
- `lead(id)`, `leads()`: the rows.

**The specifier (WP-2828).** A `decltype(...)::` or splice specifier is
not a name: the names of its operand have their own entries, and the
scope it denotes is a type, not a declaration a component entry could
link. Rather than an entry for the specifier (a new kind of entry, which
the identifier accounting of §18.8 and every client's "one entry per
written name" would have to except), the component after it records the
specifier in two places: its `qualifier` is `SPECIFIER`, so a client
sees that the name is qualified (before WP-2828 it was `NONE`, and its
lookup provenance re-ran an unqualified walk), and its row's `spec` is the
specifier's first token, so `qualified_lo` reaches it. The parser takes
the link from `WrittenRefs::specifier_link(first)` where it parses the
specifier ahead (`Parser::annotate_decltype_scope`,
`set_decltype_scope`), through the scratch list of the leading `::`
(bit 30 of the in-flight link marks a specifier). A pack-index-specifier
needs neither: its pack's name is a component entry already.
A member lookup through a type-valued specifier records the class
searched in a `Member` route (§18.16.4, WP-4537).

The locations are kiln token locations, as `range`'s are: a `::`
spelled by a macro (`#define G ::`, `G a::f()`) is the macro's token,
whose spelling is in the macro's body and whose expansion point is the
macro's use; a `::` cut from its name by a comment, a line break or a
line splice is at its own token; one split by a line splice (`:\` and
`:` on the next line) is at its first `:`. `:: template G<int>::x`,
`typename ::a::A<T>::type`, `p->::a::S::~S()`, the pseudo-destructor
`i->::I::~I()` (both type names share the one `::`) and the
declarator-id `::a::S::~S` each keep theirs
(`tests/conformance/written_refs/global-colons.cpp`).

**Recorded at parse.** At the three places a leading `::` starts a
qualifier (`parse_nested_name_upto`, the pseudo-destructor's
`::F::~Q`, and the scanned qualifier of a template template argument),
the parser takes the link from `WrittenRefs::global_link(colon)`
instead of `RefQualifier::GLOBAL`: a `u32` with the global bit (bit 31)
set and the `::`'s index in a scratch list of locations below it.
`push` stores it as `GLOBAL` with the `::` as the entry's lead, so no
in-flight link reaches an entry and every reader of `qualifier` is
unchanged (entry ids stay below bit 31). The `~` is noted with the
destructor name (`Parser::note_wname_dtor`) and the destructor
declarator-id. The alternative, deriving the `::` as the token before
the first component's `range.lo`, was rejected although it stores
nothing: the table's clients have no token stream after the unit is
built (an importer or a PCH consumer never had the prefix's), the
token before the first component is `template` in `:: template G<int>`,
and for a macro's `::` the text before the name is the macro's name;
skipping comments and splices would need the lexer again.

**Cost.** Off, `global_link` is one branch on the flag and returns
`GLOBAL` (the parser called nothing before), the destructor sites
test the flag they already tested, and the name the parser holds for
`with_written_name` carries one more `Loc`: nothing is allocated and the entry
is still 28 bytes (its `size_of` test). On, each leading `::` costs 4
bytes of scratch and each globally qualified entry or destructor name
a 12-byte row. On `#include <bits/stdc++.h>` (debug build, GCC 14's
libstdc++, `-std=c++26 -fsyntax-only`) the table has 209,806 entries,
8,367,460 live bytes; 641 are globally qualified and 60 are destructor
names, 701 rows (8,412 bytes) and at least 641 scratch locations (2,564
bytes): about 11 KB, 0.13% of the table. Every `q=::` of its dump has
its position. WP-2828: `specifier_link` is the same one branch off;
on, a specifier costs 4 bytes of scratch and its entry a row, and a row
is 16 bytes (the `spec` word). On the same header (WP-2828's tree, the
same build and flags) the table has 254,158 entries; 3 are qualified by
a `decltype(...)::` specifier, 641 globally and 60 are destructor names,
704 rows (11,264 bytes); every `q=specifier` of its dump has its
position. WP-2820's `close` word makes a row 20 bytes (§18.13.8).

**Carriage.** The PCH section (§18.10.1) carries the rows as
`WrittenRefsSection::leads`, validated sorted, in range, each `::`
on an entry whose qualifier is `GLOBAL`, each specifier token on one
whose qualifier is `SPECIFIER` and each closing token on an `operator`
entry; the scratch list is never
carried (no in-flight link outlives its name). The image's `refs`
section (spec/modules.md §11.11) ends with them, (entry, colon, tilde,
spec, close) as five words with `NONE` for an absent location, its
locations in the offset check, validated as the snapshot's (a `close`
only on an `operator` entry); a `SPECIFIER` qualifier is the word
`Q_SPEC`. PCH `FORMAT_VERSION` 147, `IMAGE_VERSION` 80 (146 and 79 are
WP-2091's); the `spec` word and `SPECIFIER`: `FORMAT_VERSION` 161,
`IMAGE_VERSION` 87 (WP-2828); the `close` word: `FORMAT_VERSION` 164,
`IMAGE_VERSION` 88 (WP-2820).

**Tests.** `crates/kiln_ast/src/written_refs.rs`
(`leading_colons_and_tildes_are_kept_beside_the_entry`: the link,
normalization, off, `name_lo`, `qualified_lo`, sorted insertion,
truncation), `written_refs_carry.rs` (the rows round trip; a `::` on an
entry that is not globally qualified is rejected),
`crates/kiln_sema/src/bmi_image/refs.rs` (the rows round trip; a row of
no entry, a `::` on an entry without one and rows out of order are
rejected), `crates/kiln_parse/tests/written_refs.rs`
(`leading_colons_and_tildes_through_the_api`: a macro's `::`, a
comment between, the destructor's `MemberExpr` at its `~`),
`tests/conformance/written_refs/global-colons.cpp`, and the carriage
goldens: `Inputs/refs_pch.h` and `Inputs/refs_mod.cppm` end with a
`p->::N::Pt::~Pt()`, so `pch.refs` (through the snapshot and as text)
and `module.refs` (through the image and replayed) show the same
`q=::` and `tilde=` positions.

### 18.12 The found set of a dependent entry (WP-2472)

A `DEPENDENT` entry has no entity (§18.2): what it names is decided per
specialization (§18.9). But for most dependent names a lookup already
ran at the template definition, and its result constrains every
specialization: ordinary lookup of an unqualified dependent call's name
([temp.dep.candidate]/1), qualified lookup in a non-dependent scope, and
class member lookup in the current instantiation ([temp.dep.type]/6). A
tooling client renaming a declaration must know which declarations
such a name found, also in a template no specialization of which was
instantiated. The found set is that result.

#### 18.12.1 Contract

- **Names in array bounds.** A dependent name in an array bound whose
  value is known but whose expression is instantiation-dependent
  (`char (*)[sizeof(sizeof(f(T())))]`) is an entry like any other: the
  constant array type keeps the expression (spec/types.md §7.2 "Kept
  bounds"; WP-2720), so the entry's set is reachable from the
  declaration's written type, and each specialization substitutes the
  bound and records its row (§18.9).

- **Definition.** The found set of a `DEPENDENT` entry is the result of
  the name lookup the standard performs for its name in the template
  definition: unqualified lookup from the name's position
  ([basic.lookup.unqual]) for an unqualified name; qualified lookup in a
  non-dependent scope ([basic.lookup.qual]); class member lookup in the
  current instantiation ([class.member.lookup], [temp.dep.type]). It is
  fixed when the entry is made and never changes: a declaration that
  appears after the name is not in it (in a complete-class context the
  whole class is visible, [class.mem.general]).
- **Same switch as the table.** Recorded only when
  `ParseOptions::written_refs` is on, by the parse-time site that makes
  the entry (`note_written_name`, beside its pattern node, §18.9.4).
  Off, nothing changes: no branch is added (every recording site is
  inside a function that already returns when the table is off, and the
  rows are removed only where an overloaded name's pending patch, which
  exists only when on, is resolved). Names parsed for the table alone
  (§18.8: no pattern node) get no set.
- **Where the facts come from.** An overload set's list is the pattern
  node's own: the declarations of the `UnresolvedLookupExpr`, which
  instantiation itself selects from (spec/sema-templates.md §3.5), with
  their using-shadows and naming class, or the set of an overloaded
  member access (a `MemberExpr` of overloaded type). A dependent member
  access of the current instantiation (`this->a(t)`, `C::a(t)`, `a(t)`
  with an implicit `this`, `this->template mt<T>(t)`) re-runs, at the
  recording site, the class member lookup that decided it was dependent
  (`Sema::current_member_lookup`, which `try_dependent_member_q` uses
  too) or, for an implicit `this`, the scope walk: the same pure
  functions over the same scopes, as §18.7.1 re-runs the walk.
- **Storage.** A sparse side table: one row (entry, set) per entry with
  a set, sorted by entry by construction, read by binary search; the
  sets interned by content (elements, `how`, flags), one copy each. The
  28-byte entry does not change. A callee recorded before its arguments
  and then resolved at the definition loses its row
  (`WrittenRefs::resolve`, `written_call_failed`): its entry is no
  longer `DEPENDENT`. `truncate` drops the rows of the entries it drops.
- **Read access** (`kiln_ast::written_refs`):
  `found_at_definition(id) -> Option<FoundSet>`: `None` when the entry
  is not `DEPENDENT` or no lookup ran at its definition, else the set
  (`decls: &[FoundDecl]`, `how`, `flags`; `is_closed()`, `adl()`,
  `dependent_base()`, `unresolved_using()`, `contains(d)`);
  `found_set_id(id)` (equal ids are equal sets), `found_set(s)`;
  `found_udir(id, decl)`: the using-directive the definition lookup
  found an element through (§18.9.1's, by the element's `decl`);
  `entries_finding(d)`: the dependent entries whose set has `d` as an
  element's `decl` (a first declaration) or `found` (a using-shadow);
  `Ast::spec_origin(&row)`: the element a per-specialization row
  selected (§18.12.4).
- **Rename.** A rename of `d` edits the main-table entries naming `d`
  (§18.1), the entries of `entries_finding(d)`, and the pattern entries
  of `specs_naming(d)` (§18.9.1). For an entry of `entries_finding(d)`,
  a scan of its set's `decls` tells whether `d` is every element (the
  name always names `d` or a specialization of it), one of several (the
  edit renames a name other declarations share), or `d` is reached
  only through a using-shadow.

#### 18.12.2 Kinds

| entry (§18.9.4 pattern node) | the set is | `flags` |
|---|---|---|
| unqualified dependent call `f(t)`, a template-id `f<T>(t)`, an operator-function-id `operator+(t, t)` (`UnresolvedLookupExpr` with ADL) | ordinary unqualified lookup at the name | `ADL`: argument-dependent lookup at each instantiation adds to it |
| the same, nothing visible (`g(t)`, an assumed template name `get<0>(t)`, [temp.names]/3) | empty: lookup ran and found nothing | `ADL`: only argument-dependent lookup can resolve it |
| `(f)(t)`, `::f(t)`, `N::f(t)` with several overloads | unqualified (parenthesized) or qualified lookup | none: closed, every instantiation selects from it |
| a friend function template specialization with dependent arguments or type (`friend void f<>(T);`, `friend void n::f<T>(T);`, §18.4) | the function templates ordinary or qualified lookup of the name found at the definition | none: closed, each instantiation matches one of them ([temp.friend]/1.3) |
| one visible `f` with argument-dependent lookup suppressed (a block-scope declaration, a class member), one member found by `this->a(t)` | no set: resolved at the definition, the entry has its entity | |
| `this->a(t)`, `C::a(t)`, `a(t)` (implicit `this`), `this->mt(t)`, `this->template mt<T>(t)`: members of the current instantiation (`CXXDependentScopeMemberExpr`, or an overloaded member access) | class member lookup in the current instantiation: members of the pattern class and its non-dependent bases | none when the class searched has no dependent base, or declares the name itself (its declaration set is the result, a base's member of the name is hidden, [class.member.lookup]/2; a using-declaration of a non-dependent base's member counts, one of a dependent base's member does not; WP-3450); else `DEPENDENT_BASE`: the instantiation looks the name up again, and a different result is ill-formed ([temp.dep.type]/6; not diagnosed, §18.12.6) |
| a name a dependent using-declarator introduces (`using B<T>::bm; ... bm(t)`) | the class's lookup result, the `UnresolvedUsingValue` an element | `UNRESOLVED_USING`: what it names exists per specialization only |
| `T::x`, `B<T>::bm(t)` (a dependent qualifier), `t.m(t)`, `this->bm(t)` naming nothing the class declares in a class with a dependent base (a member of an unknown specialization), `using B<T>::bm;` itself, `typename T::ty`, a dependent nested-name-specifier component | no set (`None`): no lookup runs at the definition; all knowledge is per specialization (§18.9) | |
| a dependent operator `t + t`, a fold's operator, a `co_await` in a coroutine template (§18.13.6) | the definition-context lookup of `operator@` (`Ast::dependent_oper_candidates`, §8.5; recorded unconditionally for `co_await`, WP-3805, and for binary `->*` folds, WP-3842, even when written operands are non-overloadable) | `ADL` |
| a dependent `t[i]`, `t(x)`, `t->m`, `t = u`, `new T`, `delete p` (§18.13.6) | no set: no definition-context lookup ([over.match.oper]/3.1: member candidates only; [expr.new]/12, [expr.delete]/9: the class's scope, then the global scope) | |

An unqualified name in a class template with a dependent base: the
dependent base is not examined, at the definition or at instantiation
([temp.dep.general]/4); a set found at namespace scope stays closed or
`ADL` and gets no `DEPENDENT_BASE`. A failed call (`UNRESOLVED`) has no
set. Argument-dependent lookup in the definition context is not
precomputed into the set: its declarations appear as rows with
`how=adl` (§18.9), as do hidden friends, which ordinary lookup never
finds ([class.friend]/7) and so are never elements.

**Qualified dependent calls (WP-3719).** For a qualified callee in a
dependent call, kiln matches `clang++-19` and `clang++-22` on both the
pattern AST node and the written-reference entry:

- **Single non-template function** (`N::f(t)`, `::f(t)`, or through a
  using-declaration `using M::f;` inside `N`): resolved at the template
  definition to a `DeclRefExpr` whose `DeclRefExtra::qualifier` keeps
  the written nested-name-specifier (`N::` or `::`) and whose
  `DeclRefExtra::found_decl` is the `UsingShadow` when reached through a
  using-declaration; the enclosing `CallExpr` is dependent through its
  argument. The entry is not `DEPENDENT`: `entity` is the function's
  first declaration, `found` is the `UsingShadow` if any,
  `how == Qualified`, `qualifier` is `Entry` or `Global`,
  `found_at_definition` is `None`, and no per-specialization row is
  recorded.
- **Several overloads, a single function template, an overload set with
  a function template, or any function template-id** (`N::g(t)`,
  `N::ft(t)`, `N::ov(t)`, `N::h<T>(v)`, `N::h<int>(t)`,
  `N::template h<T>(v)`, and global `::g(t)`, `::ft(t)`, `::h<T>(t)`,
  `::h<int>(t)` — including a single function template with concrete
  explicit template arguments called with a dependent argument): an
  `UnresolvedLookupExpr` with ADL clear (`aux() == 0`; qualified names
  suppress argument-dependent lookup, [basic.lookup.argdep]/1) and the
  qualifier kept in `templates.expr_nns` (`NnsKind::Namespace`,
  `NnsKind::Type`, or `NnsKind::Global`). The entry is `DEPENDENT`
  (`entity == None`, `how == None`, `qualifier` `Entry` or `Global`),
  and `found_at_definition` is `Some` with a closed set (`flags == 0`,
  `is_closed()`, `!adl()`, `how == Qualified`) holding every declaration
  qualified lookup found. Each element's `decl` is the first declaration
  and `found` is the visible declaration lookup saw at that point — the
  `UsingShadow` when lookup reached it through a using-declaration
  (`using M::f;` inside `N`), else the visible redeclaration (matching
  `Route::found`, §18.16.4, WP-4083); each instantiation's `SpecRef` row
  selects an element of the set and keeps that `UsingShadow` in `found`
  when the selected candidate was reached through one.
- **Dependent qualifier** (`T::f(t)`, `B<T>::f(t)` — a
  `DependentScopeDeclRefExpr` storing its nested-name-specifier on the
  node; `this->B<T>::mf(t)` — a `CXXDependentScopeMemberExpr` with its
  qualifier in `templates.expr_nns`): no lookup runs at the definition,
  so the entry is `DEPENDENT` with `found_at_definition == None` and all
  resolution is per specialization (§18.9).

#### 18.12.3 The element

`FoundDecl { decl, found }` (8 bytes), as `oper_lookup::OperCandidate`:
`decl` is the entity's first declaration (through a using-declaration:
what it names); `found` is the visible declaration lookup actually saw at
that point — the `UsingShadow` when found through a using-declaration,
else the visible redeclaration, without collapsing via `first`, matching
`Route::found` (§18.16.4, WP-4083). Every element satisfies
`decl == Ast::first(Ast::strip_shadow(found))`.
A dependent using-declarator is an element by itself (`decl` its
`UnresolvedUsingValue`). The elements are in the order overload
resolution enumerates them (innermost scope first, newest first);
clients treat them as a set. `how` is the definition lookup's kind:
`Unqualified`, `Qualified` (after a qualifier) or `Member` (after `.`
or `->`), by the entry's syntax (the entry's own `how` stays `None`,
§18.7.2). The flags are `FOUND_ADL` (1), `FOUND_DEPENDENT_BASE` (2)
and `FOUND_UNRESOLVED_USING` (4); no flag is `is_closed()`. `None`
(no definition lookup) and `Some` with no element (lookup ran, found
nothing) differ.

#### 18.12.4 The join with the per-specialization rows

The set is the specialization-independent half, a row (§18.9) one
specialization's selection. For a row `r` of an entry with set `S`, in a
specialization without errors: `r.how == Adl` implies `S` has `ADL` and
`r` is not from `S`; otherwise `spec_origin(r)` is an element's `decl`,
where `spec_origin` is the first declaration of what lookup found
(`found`, else `entity`, a using-shadow looked through), mapped by
`Ast::instantiated_from` to the pattern's member when it is a member of
a class template specialization, and a variable template's
specialization to its template. A row whose `how` is `Both` is from
`S` too. Exceptions, each visible to the client: an ill-formed
specialization (kiln's two-phase recovery selects a declaration found
after an error, spec/sema-templates.md §3.5), `DEPENDENT_BASE` (a member
of a dependent base), `UNRESOLVED_USING`, a `SPEC_BUILTIN` row (a built-in
operator selects no declaration, §18.13.6), an `operator` row whose `how`
is `Member` (a member operator function, a function call operator or a
surrogate's conversion function is looked up in the operand's class at
instantiation, [over.match.oper]/3.1, [over.call.object]/2, and is never
in the definition's set, which holds the non-member candidates), and a
member of a closure type
(`[&]<int I>() {...}.template operator()<1>()` in a function template:
the lambda-expression of each specialization defines a new closure type
([expr.prim.lambda.closure]/1), and kiln keeps no link from its members
to the pattern closure's, so `spec_origin` returns the specialization's
call operator template). The invariant is tested over
the written-reference corpus and the §18.8 directories
(`spec_rows_agree_with_definition_sets`).

#### 18.12.4.1 The join with the pattern nodes (WP-3717)

In the other direction, a tooling client walking the AST that reaches an
ADL `UnresolvedLookupExpr` (`ExprNode::aux() != 0`) or a dependent
operator node with `Ast::dependent_oper_candidates(e) == Some(cands)`
(§8.5), parsed with `ParseOptions::written_refs` on, joins its
written-reference entry and definition found set directly:

- `e` is the §18.9.4 pattern node of exactly one entry per written
  token: `PatternNode::Expr(e)` for an ADL `UnresolvedLookupExpr`, and
  `PatternNode::Oper(e, slot)` for a dependent operator (`slot = 0`, and
  `slot = 1` as well for a binary `CXXFoldExpr` or a still-dependent
  `BinaryOperator` rebuilt by expanding one).
- Each such entry is `DEPENDENT` (`REF_DEPENDENT` set) with
  `found_at_definition(entry) == Some(S)`.
- The elements `S.decls` (`FoundDecl { decl, found }`) are exactly the
  node's own declarations — `Ast::unresolved_found_pairs(e)` or `cands`
  — normalized by §18.12.3 (`decl` is the entity's first declaration
  through any using-shadow; `found` is the using-shadow when present,
  else the visible redeclaration lookup saw).
- `S` carries `ADL` (`S.adl()`) if and only if the node has ADL on:
  every ADL `UnresolvedLookupExpr` and every dependent operator node's
  set has `ADL`, and every non-ADL `UnresolvedLookupExpr` that is a
  pattern node of a `DEPENDENT` entry with a found set has `!S.adl()`
  (and the same normalized elements when written).
- Conversely, every `DEPENDENT` entry whose `found_at_definition`
  carries `ADL` has at least one §18.9.4 pattern node, and each of its
  pattern nodes is an ADL `UnresolvedLookupExpr` or a dependent operator
  with `dependent_oper_candidates(e) == Some(_)` whose normalized
  elements equal `S.decls`, except a `DependentCoawaitExpr` (below).

Nodes inside discarded `if constexpr` branches and unevaluated operands
(`sizeof`, `decltype`, `noexcept`) are parsed like any other pattern
expression and obey the invariant without exception. The exceptions,
each visible to a client through public `Ast` and `WrittenRefs` APIs:

- **Callee resolved at the definition.** A template pattern's
  `UnresolvedLookupExpr` whose non-dependent call resolved at the
  definition still maps via `pattern_entry(PatternNode::Expr(e))` to its
  entry, but `WrittenRefs::resolve` cleared `REF_DEPENDENT`, filled
  `entity`, and dropped its found-set row (`found_at_definition == None`).
- **Failed call (`UNRESOLVED`).** A failed non-dependent call in a
  template pattern has `REF_UNRESOLVED` set and `REF_DEPENDENT` cleared
  with `found_at_definition == None` (`written_call_failed`); a failed
  call outside a template is a child of a `RecoveryExpr` and has no
  pattern node.
- **Synthetic `operator[]` callee.** A dependent multi-index or
  pack-expansion subscript (`m[1, 2]`, `m[is...]`) builds an empty ADL
  `UnresolvedLookupExpr` naming `operator[]` as the callee of a
  `CXXOperatorCallExpr` (`ast.exprs.callee(parent) == e`,
  `ast.unresolved_name(e) == DeclName::operator(Subscript)`). It has no
  written name token and no `PatternNode::Expr`; the `[` token is
  `PatternNode::Oper(parent, 0)` with no found set (§18.12.2).
- **Unattached temporary callee or node parsed for the table alone
  (§18.8).** A temporary ADL `UnresolvedLookupExpr` built for a call
  that resolved to a `DeclRefExpr` (outside a template or during
  instantiation) is unattached in `ExprArena` (not in
  `for_each_written_expr` and not a child of any `Expr`). An expression
  parsed with `set_pattern_nodes(false)` for the table alone (GNU
  thread-safety attribute arguments, §18.8) is likewise unattached from
  the written AST and types, with a `DEPENDENT` entry at its location
  that has neither a pattern node nor a found set.
- **Node rebuilt by substitution outside an instantiation.** An ADL
  `UnresolvedLookupExpr` or dependent operator node built by
  `Substituter` outside a specialization (not in `for_each_written_expr`,
  such as partial-specialization self-deduction, out-of-line member
  template return-type rebuilding in the current instantiation, or a
  discarded SFINAE/constraint `RecoveryExpr`) has no pattern node; the
  parsed pattern node at the same `loc()` holds the entry. A
  still-dependent node rebuilt inside an instantiation (such as a
  generic lambda's body) becomes a further pattern node of the same
  entry (§18.9.4) and obeys the invariant.
- **Built-in unary operator on an arithmetic template parameter.** A
  partial substitution can rebuild a built-in operation such as
  `!Self` with a type-dependent `SubstNonTypeTemplateParmExpr` operand
  when `Self` has a fixed arithmetic type and a dependent argument.
  This unwritten copy can carry a candidate set. Its original operator
  is built-in and has no `operator` entry. Clients can identify the
  copy by matching the operator kind and location and the substituted
  operand's parameter and location to the original `DeclRefExpr`.
- **Constraint normalization spine (`&&` / `||`, WP-3775).** Every `&&`
  and `||` on a constraint's normalization spine ([temp.constr.normal]/1:
  the normal form of `(E)` is that of `E`, of `E1 || E2` a disjunction,
  of `E1 && E2` a conjunction) is a constraint combinator ([temp.constr.op]/1),
  never an overloadable operator, and records neither
  `dependent_oper_candidates` nor an `operator` written-reference entry.
  This covers requires-clauses at top level and inside parenthesized
  sub-expressions to any nesting depth (template-head, trailing, and
  lambda requires-clauses, e.g. `requires (A<T> && B<T>) || C<T>`,
  `requires ((A<T>)) && (B<T> || C<T>)`), concept definitions
  (`concept C = A<T> && B<T>;`, `concept E = (Pred<T>::value && B<T>) || Pred<T>::other;`),
  nested requirements (`requires { requires Pred<T>::value && B<T>; }`),
  and constraints rebuilt by substitution or instantiation (friend heads,
  CTAD guides, nested requirements, PCH snapshots, and module declaration
  images), while keeping the clang-identical `BinaryOperator` / `ParenExpr`
  AST shape.
  Operators inside an atomic constraint — under `!` (`requires (!(A<T> && B<T>))`),
  inside a function-call argument, a cast (`bool(a && b)`, `(bool)(a && b)`,
  `static_cast<bool>(a && b)`), a requires-expression's simple or compound
  requirement (`requires { a && b; }`), a template argument (`Box<(a && b)>::v`),
  a comparison/conditional/comma operand (`(a && b) == true`, `(a && b ? true : false)`,
  `(a && b, true)`), or any expression outside a constraint — are not on
  the spine and keep their candidate sets and `operator` entries.
  Fold-expressions over `&&` / `||` in constraints (`(E && ...)`, `(E || ...)`,
  [temp.constr.fold]) are likewise not treated as spine operators: before
  C++26 kiln normalizes them as atomic constraints (`normal.rs`), and in
  all language modes satisfaction (`sat.rs`) expands `CXXFoldExpr` via
  `Substituter::fold` / `act_on_binary` using `oper_rebuild_set` and
  `note_written_spec_fold`, so a fold with an overloadable operand (such as
  `(Pred<Ts>::value && ...)`) keeps its candidate set and `operator` entry
  (while a fold over `bool` concept-ids such as `(A<Ts> && ...)` already
  records neither because `bool` cannot overload).
- **Dependent `co_yield` (forward direction).** A dependent `CoyieldExpr`
  records its definition-context `operator co_await` lookup set in
  `dependent_oper_candidates` for two-phase lookup (WP-3805), but has no
  written-reference entry of its own (`co_yield`'s `operator co_await` is
  recorded as a token-less selection, §18.13.6, §18.15). Every
  `DependentCoawaitExpr` now unconditionally records
  `dependent_oper_candidates` and joins its `PatternNode::Oper(e, 0)`
  entry in both directions (WP-3805).

The invariant is tested over the written-reference corpus and the §18.8
directories (`pattern_nodes_join_definition_sets`), and the full
constraint-spine rule by `constraint_spine_lookups.rs`,
`found-constraint-spine.cpp`, and
`constraint_spine_round_trip_through_{pch,module_image}` in
`written_refs_carry.rs`.

#### 18.12.5 The dump

The entry's line ends with `def=<n>`, then `+adl`, `+base` and `+using`
for the flags; then one line per element, before the entry's `spec=`
lines (§18.9.5), sorted by the position of the element's `decl` (the
main file first):

```
<lo>-<hi>  <role>  '<spelling>' def=<decl> [found=<found>] [udir=<ns>@<line>:<col>]
```

`<decl>` and `<found>` print as an entity does (§18.6; `found=` is printed
whenever `e.found != e.decl`, whether a using-shadow or a visible
redeclaration, WP-4083), `udir=` as §18.7.5's. The dump through a PCH or a
module image equals the dump with the source as text.

#### 18.12.6 Cost and carriage

**Cost.** Off: zero (no branch added; the tracked memory totals on
`<bits/stdc++.h>` are byte-identical to the base, and the 29
`bench/oven` counters are identical). On: 8 bytes per row, 12 per
distinct set and 8 per element, plus the content index. Measured
(WP-2472, against the base, recording off and on, interleaved, three
rounds each, `-fsyntax-only -fkiln-dump-written-refs
-fkiln-memory-report`): `<bits/stdc++.h>` at `-std=c++26` has 11483
entries with a set of 25302 dependent entries (8829 closed, 1212
`ADL`, 784 `DEPENDENT_BASE`, 658 `DEPENDENT_BASE` and
`UNRESOLVED_USING`; 5525 of one element, 3390 of two); the table's
tracked memory grows from 8366308 to 8687172 bytes (+320864, +3.8%;
+0.6% of the TU's 51.3 MB tracked total). LLVM's `SemaExpr.cpp` at
`-std=c++17`: 10662 entries with a set of 24652, +265784 bytes
(23340264 to 23606048, +1.1%; +0.1% of 219 MB). Peak RSS grows by
5.5 MB and 4 MB (the dump's text, 32468 and 24506 more lines, most of
it); wall time is within the shared host's run-to-run noise (medians
1.68 s and 1.45 s, 7.51 s and 7.18 s, base and new). Off: the memory
report of both TUs is byte-identical to the base's, and the 29
`bench/oven` `-fconstexpr-report` counters (all but `wall_us`) are
identical.

**Carriage.** The PCH section (§18.10.1) carries the rows, the sets and
the elements (`WrittenRefsSection::found_rows`, `found_sets`,
`found_decls`), validated on read: rows sorted and in range, each set a
run of the elements, no set interned twice; the content index is
rebuilt. The image's `refs` section (spec/modules.md §11.11) ends with
the sets (`how`, flags, `decl, found` word pairs) and the rows (entry,
set) of the unit's own entries; an element the image cannot carry fails
the image and the importer replays (§18.10.2). A prefix or unit made
with recording off has no entries at all, so there is no "entries
without sets" state (§18.10.3). PCH `FORMAT_VERSION` 154,
`IMAGE_VERSION` 82.

Not done: the [temp.dep.type]/6 rule that a member of the current
instantiation whose lookup in the instantiation differs from the
definition's is ill-formed is not diagnosed (kiln looks the name up
again in the instantiated class and does not compare); folding the
per-candidate using-directives of §18.9.1 into the elements.

#### 18.12.7 Tests

`crates/kiln_ast/src/written_refs.rs` (`found_sets_are_interned`,
`found_rows_follow_their_entries`, `off_records_no_found_set`: the entry
still 28 bytes, interning, a popped row, truncation, off),
`written_refs_carry.rs` (`found_sets_round_trip_and_are_validated`,
`constraint_spine_round_trip_through_pch`,
`constraint_spine_round_trip_through_module_image`),
`crates/kiln_sema/src/bmi_image/refs.rs` (the sets and rows round trip
and are validated), `crates/kiln_parse/tests/written_refs.rs`
(`rename_by_found_set`: all subjects, none, mixed;
`qualified_dependent_call_forms`: AST kind, ADL bit, `expr_nns`/qualifier,
entry state, closed found sets, using-shadows, and `SpecRef` rows across
qualified dependent call shapes, WP-3719;
`lambda_requires_and_enclosing_dependent_names`: lambda template-head and
trailing requires-clause entries, found sets, `enclosing == call_op`, and
enclosing-dependent rows in called and uncalled generic lambdas, WP-3718),
`crates/kiln_parse/tests/constraint_spine_lookups.rs`
(`spine_operators_record_nothing_and_non_spine_keep_lookups`,
`overloaded_logical_op_in_atomic_vs_spine`: full constraint-spine vs
atomic-constraint operator lookup and written-ref contract, WP-3775),
`crates/kiln_parse/tests/written_refs_accounting.rs`
(`spec_rows_agree_with_definition_sets`: §18.12.4 over the corpus and
the §18.8 directories; `pattern_nodes_join_definition_sets`: §18.12.4.1
over the same directories plus `unresolved.cpp`), and
`tests/conformance/written_refs/found-*.cpp`:
one visible declaration (`found-one`), three through a declaration, a
using-declaration and a using-directive (`found-several`), none
(`found-none`), a hidden friend (`found-hidden-friend`), a later
overload (`found-later-overload`), closed sets and a block-scope
declaration (`found-closed`), every qualified dependent call form
(`found-qualified-calls`, WP-3719), members of the current instantiation
(`found-this`) and with a dependent base, an unknown specialization and
a dependent using-declarator (`found-this-base`), every `this->`,
qualified and unqualified form in a class with a dependent base, closed
when the class declares the name, `+base` when a non-dependent base
does (`this-member-dependent-base`, WP-3450), function template-ids
and an assumed template name (`found-template-id`), an
operator-function-id call and an operator expression
(`found-operator`), the node-to-set join regression cases
(`found-node-join`, WP-3717), the constraint normalization spine vs
atomic-constraint cases (`found-constraint-spine`, WP-3775), lambda
requires-clauses and enclosing-dependent names in generic lambdas
(`lambda-requires-and-enclosing`, WP-3718), and the carriage goldens through a PCH and as text
(`found-pch`, `found-pch-include`) and through a module image and
replayed (`found-module-image`, `found-module-replay`). The goldens of
the earlier stages with dependent entries gain their `def=` lines.

### 18.13 Operator uses and user-defined literals (WP-2820)

Stage 6: the written tokens whose overload resolution or literal
operator lookup selects a function. A renamer of `operator==` or of
`operator""_km`, or a tool that removes an operator overload, finds
every use through the table without walking the AST.

#### 18.13.1 The rule

A written token that makes overload resolution select a function gets
an entry naming it, as any other entry (§18.2: a function template's
specialization when one was selected, `found` the template or the
using-shadow lookup found it through):

- the operator token of an operator expression whose operand of class
  or enumeration type made it an overloaded-operator use
  ([over.match.oper]/1-2, [over.sub], [over.call], [over.ref],
  [over.inc], [over.ass]), role `operator`;
- the ud-suffix of a user-defined literal ([lex.ext]/2-8,
  [over.literal]), role `ud-suffix`;
- the `new` and `delete` keywords of a new- or delete-expression
  ([expr.new]/12, [expr.delete]/9), naming the allocation or
  deallocation function, and the `co_await` keyword of an
  await-expression ([expr.await]/3.3), naming the `operator co_await`
  applied or recorded as `REF_BUILTIN` with its ADL set when none
  applies, role `operator` (stage 6c, WP-2911, WP-3790).

When overload resolution runs for an operator expression because an
operand has class or enumeration type ([over.match.oper]/1-2) and
selects a **built-in** candidate ([over.built]; e.g. `e == e` on an
enumeration, `c + 1` with `operator int`, `&s` on a class object, or
`s[0]` with `operator int*`), the token gets an `operator` entry with
no entity, flag `REF_BUILTIN` (bit 6, `64`, distinct from
`REF_UNRESOLVED` and `REF_GROUP`), `how=builtin`, dumped `(builtin)`,
and the associated ADL set when non-member ADL ran (not for member-only
`[]`; WP-3701). It is the non-dependent counterpart of §18.13.6's
`SPEC_BUILTIN` rows. Built-in `,`, `&&`, `||`, unary `&`, compound
assignments (`+=`, etc.), `++`/`--`, and `->*` with a class or
enumeration operand all run operator overload resolution with ADL
([over.match.oper]/1-2) and therefore get a `REF_BUILTIN` entry with
their associated set. A row exists only when operator overload resolution ran; the following
forms run no operator overload resolution (or record no main-table
entry) and therefore have no entry (WP-3791):

- an operator with no class or enumeration operand (`1 + 2`, `p + 1` on
  a pointer, `cp ->* pm` on a pointer to class and a pointer to member;
  [over.match.oper]/1);
- an operator that is never overloadable (`?:`, `.*`, `::`, `.`,
  `sizeof`, `alignof`, `typeid`, `noexcept`, casts, GNU `__real__`,
  `__imag__`, `__extension__`);
- simple assignment `=` with a non-class left operand: for `e1 = e2` on
  an enumeration, resolution runs among built-in candidates only (no
  non-member lookup); kiln records no entry; for `i = c` / `i = e`
  (`int = class` or `int = enum`), clang's DR507 path performs no
  operator overload resolution for built-in assignment to a non-class
  left operand;
- subscript `[]` with no class operand, including `p[e]` and `e[p]` with
  an enumeration index (`operator[]` is member-only, [over.sub]/1, and
  clang runs operator overload resolution for `[]` only when an operand
  has class type; `p[c]` and `s[0]` when the class has no `operator[]`
  and converts to a pointer do run overload resolution and get a
  `REF_BUILTIN` entry with no ADL set);
- unary `&` forming a pointer to member (`&C::m`, [expr.unary.op]/3:
  never invokes `operator&` even when `m` has class or enumeration
  type);
- a normal function call `f(s)` or pointer-to-function call `fp(s)`
  whose callee does not have class type ([over.call.object] applies only
  to a class object callee);
- built-in `p->m` whose left operand is a pointer rather than a class
  object ([over.ref]/1, member-only);
- logical `&&` and `||` on a constraint's normalization spine
  ([temp.constr.op]/1, WP-3775: constraint conjunctions and disjunctions
  never perform operator overload resolution);
- any operator in C mode (`-x c`, where operator overloading does not
  exist).

For `co_await e` where no `operator co_await` applies (the awaitable is
its own awaiter), overload resolution still ran on the post-`await_transform`
awaitable, so `co_await` gets a `REF_BUILTIN` (`how=builtin`) main-table
entry — or a `SPEC_BUILTIN` spec-table row in templates — carrying that
awaitable's associated ADL set (§18.13.6, WP-3790).

A call the compiler makes with no written token of its own has no
main-table entry (its range would collide with the operand's own name);
instead, implicit conversions, range-for iterator operations,
structured-binding `tuple_size`/`tuple_element`/`get`, `new`/`delete`
allocators and destructors, coroutine awaiter and promise calls, and the
bodies of defaulted comparisons are recorded in the token-less
selections table (§18.15), keyed by the AST node that causes them. An
explicit operator call (`a.operator+(b)`, `operator+(a, b)`,
`operator""_k(12)`) is a name, unchanged (§18.2, §18.11.1): its `(` is a
function call, not an operator use.

`REF_MEMBER` is not set on an `operator` entry (it means "written
after `.` or `->`"); a member candidate is told by `how=member`.

#### 18.13.2 Per form

| written | entries | range | entity |
|---|---|---|---|
| `s + s`, `t += s`, `-m`, `!m`, `++m`, `m++`, `x = y`, `a == b`, `a <=> b`, `&m` (overloaded) | one | the operator token (`and` and digraphs as written) | the selected `operator@`, member or not, a hidden friend, an operator template's specialization |
| `a = b` with an implicitly declared copy or move assignment, `a == b` with a defaulted or implied `operator==` | one | the token | the implicit or defaulted declaration ([class.copy.assign], [class.compare.default]) |
| `a[b]`, `a[b, c]` | one | the `[` (`<:`); `close(id)` the `]` | `operator[]` |
| `f(x)` on a class object, a lambda, a static or explicit-object `operator()` | one | the `(`; `close(id)` the `)` | `operator()` (a generic lambda's specialization, `found` the template) |
| `c(x)` through a surrogate call function ([over.call.object]/2) | one | the `(`; `close(id)` the `)` | the conversion function to a pointer or reference to function |
| `p->m` through `operator->` ([over.ref]/1) | one per `operator->` applied, in application order | the one `->` token | each `operator->` |
| `m, 4` with an overloaded `operator,` | one | the comma | `operator,` |
| a rewritten comparison | one or two (§18.13.3) | the written token | the selected candidate |
| a user-defined literal | one per suffixed piece (§18.13.4) | the suffix | the literal operator |
| a built-in operator on a class or enumeration operand (WP-3701) | one | the operator token (`close(id)` for `[]`) | none (`REF_BUILTIN`, `how=builtin`, dumped `(builtin)`, plus ADL set when non-member ADL ran) |
| a built-in operator on fundamental/pointer operands, an implicit conversion | none | | |

Commas between the arguments of a multi-argument `operator[]` or a
call are separators, not operators. clang builds the overloaded comma
of a C-style cast's parenthesized operand (`(void)(m, 4)`) at the `(`
(`ParenListExpr`); kiln builds the call there too, and the entry is at
the comma itself. Operators in requires-expressions, unevaluated
operands (`sizeof`, `decltype`, `noexcept`) and default arguments are
recorded once at their written site, like names. In a macro an
operator token keeps its token's location (§18.5): the dump shows its
spelling position and `exp=` the outermost expansion.

#### 18.13.3 Rewritten and reversed comparisons

`a != b` selecting `operator==`, `a < b` (`>`, `<=`, `>=`) selecting
`operator<=>`, and the reversed synthesized candidates
([over.match.oper]/3.4, /8, /9) have an entry at the written token
naming the selected candidate, flagged `REWRITTEN`, and `REVERSED`
too when it is the reversed synthesized candidate (the standard counts
those among the rewritten ones, so `REVERSED` always comes with
`REWRITTEN`). Reversed: the selected call's first argument is the
written right operand.

When a relational comparison (or a reversed `<=>`) is rewritten
through `operator<=>` and the comparison of its result with zero is
itself an overloaded operator (`(a <=> b) < 0` with a user-defined
comparison category, or the standard categories' hidden friends), a
second entry at the same token names that comparison, after the first
(application order), flagged `REWRITTEN` and never `REVERSED` (it is
`0 @ (y <=> x)` when the first is reversed, not a reversed candidate
itself). A built-in comparison with zero (an integral `<=>` result)
gives no second entry. `!=`'s negation is the built-in `!`
([over.match.oper]/9).

The facts are read from the built `CXXRewrittenBinaryOperator` (its
semantic form, §5): the `!` peeled for `!=`, the `<=>` call at the
token among the operands of the comparison with zero.

#### 18.13.4 User-defined literals

| literal | entity |
|---|---|
| integer `12_k`, floating `1.5_f` (cooked) | the literal operator |
| `42_r` with only `operator""_r(const char *)` (raw) | the raw literal operator |
| `42_t` with `template <char...> operator""_t()` | the specialization `operator""_t<'4', '2'>`, `found` the template |
| character `'x'_c` and string `"ab"_s` of any encoding prefix, raw strings | the literal operator |
| `"abc"_f` with `template <Fixed F> operator""_f()` ([over.literal]/5) | the specialization, `found` the template |

- **Range**: the suffix's own source bytes, from its first character
  to the literal token's end. The start is found through the lexer's
  spelling map (`kiln_lex::source_offset`) when the token was cleaned,
  never as the end minus the suffix's length: a line splice inside the
  suffix (`5_\` newline `n`) is inside the range, as for an identifier
  with a splice, and a universal-character-name (`6_\u00e9`) is kept
  verbatim in the spelling, so its bytes map one for one. The parser
  passes the same location to sema as the literal's ud-suffix location
  (clang's `UDSuffixLoc`), where the literal operator's callee
  `DeclRefExpr` is: the callee joins its entry (§18.11.1).
- **Editable range** (`SourceManager::editable_file_range`, spec/source.md):
  the suffix's bytes for a literal in a file and for one in a macro
  argument (mapped to the argument's spelling); `None` for one in a
  macro body or made by `##`, whose suffix does not begin at an
  expansion's start. A client renaming `operator""_n` edits the
  entries with a range and reports the others.
- **Concatenation** (`"a" "b"_s "c"_s`): one entry per piece that
  carries the suffix, all naming the one literal operator
  ([lex.string.concat]/2).
- **No literal operator** (diagnosed): an entry, no entity,
  `UNRESOLVED`.
- **`how`**: `unqualified` (literal operator lookup is unqualified,
  with no argument-dependent part), `udir=` from the scope walk
  (§18.7.3). A user-defined literal is never dependent, so it has no
  per-specialization rows.

The entry starts inside a token: a client must not assume entries
start at token boundaries (the dump prints character positions).

#### 18.13.5 Failures

An operator expression whose overload resolution ran and failed (no
viable function, ambiguity, a deleted function: diagnosed) has an
`UNRESOLVED` entry at its token with no entity (and its `close` for
`[]` and `()`). Resolution ran when an operand has class or
enumeration type ([over.match.oper]/1; for `[]` and `()`, the object),
no operand is type-dependent and none contains an error. `p->m` on a
class with no `operator->` is `UNRESOLVED` too (clang's recovery
treats it as `.`). A failed built-in operator (`p + p` on pointers)
and one with an erroneous operand (`missing + a`) have none.

A new-, delete- or await-expression that failed (diagnosed: no
matching or an inaccessible allocation or deallocation function, an
ambiguous `operator co_await`, but also any other error in it, such as
its initialization or an awaiter's member, which the failed expression
does not tell apart) has an `UNRESOLVED` entry at its keyword (`::` as
its lead for `::new` and `::delete`), unless one of its operands
(placement arguments, initializer, the deleted pointer, the awaited
operand) contains an error: `delete missing` has none.

#### 18.13.6 Templates and later stages

In a template pattern a non-dependent operator (`s + s` with `s` of a
non-dependent class type) is resolved at the definition
([temp.res.general]/1) and recorded once there; nothing is recorded
for it during instantiation.

**Dependent operators (stage 6b, WP-2910).** An operator with a
type-dependent operand is a dependent name ([temp.dep.general]/2,
[temp.dep.expr]/1), bound at instantiation ([temp.dep.candidate]/1):

- **Entry.** A `DEPENDENT` entry of role `operator` at its token (the
  ranges of §18.13.2; `close` for `[]` and `()`), no entity, made when
  the operator could select an operator function in some
  specialization: an operand whose type is a class, an enumeration or
  dependent and not a pointer, array or function type (for `[]`, `=`
  and `()`: the object or callee only, [over.sub]/1, [over.ass]/1,
  [over.call]/1), or a binary `->*` fold (whose intermediate built-in
  `p ->* m` can produce a class or enumeration lvalue, WP-3842), and no
  operand containing an error. A fold over
  `int` non-type template parameters, `p + 1` with `p` of type `T *`,
  `a[i]` with `a` of type `T[3]` have no entry.
- **Found set** (§18.12.2). For an operator other than `=`, `[]`, `()`
  and `->`: the non-member candidates unqualified lookup of
  `operator@` found at the definition (`Ast::dependent_oper_candidates`,
  [over.match.oper]/3.2), flag `ADL`, `udir=` for a candidate made
  visible by a using-directive. `=`, `[]`, `()` and `->` have no set:
  their candidates are members only.
- **Rows** (§18.9). Each specialization whose instantiation reached the
  token has rows, keyed by `Ast::written_spec_key()` (a generic
  lambda's call operator specialization, a concept for a
  requirement's satisfaction check): the operator function selected,
  `how=member` for a member (carrying the non-member associated ADL set
  for every operator other than member-only `=`, `[]`, `()`, surrogate
  calls and `->`, which run no non-member lookup and have no ADL set;
  WP-3791), `how=adl`, `how=both`, or `unqualified` with the associated ADL
  set for a non-member candidate (re-running `adl_lookup_explained`
  against the entry's definition-context found set, WP-2920), `udir=`
  for one the definition's using-directive made visible (both for
  `unqualified` and `both`); a rewritten or reversed candidate
  ([over.match.oper]/3.4, /8) with `REWRITTEN` and `REVERSED` (one
  specialization may select `operator!=` directly and another
  `operator==` rewritten), two rows for `a < b` through `operator<=>`
  whose result has a user `operator<` (the `<=>`, then the `<`). A
  specialization that selected a built-in candidate ([over.built]),
  or called through a pointer to function, gets a row with flag
  `SPEC_BUILTIN`, no entity and no `found`, `how=builtin`, dumped
  `(builtin)`, plus the associated ADL set when operator overload
  resolution ran ADL on a class or enumeration operand (peeling
  implicit and user-defined conversions off the rebuilt operands; none
  for fundamental/pointer operands, WP-3701). An ill-formed specialization whose operator selects
  nothing ([over.match.oper]/3 finds no viable function, `->` on a
  class with no `operator->`) gets an `UNRESOLVED` row; one whose
  operand failed gets none. A failed substitution in a SFINAE context
  ([temp.deduct.general]/8) records no row. A specialization in which
  the operator is still dependent (a generic lambda's pattern inside a
  specialization) re-keys its rebuilt node (`PatternNode::Oper`,
  §18.9.4) for the next level.
- **Keyed rows** (§18.14). An operator token in a partial
  specialization's argument list is reached by a match, not by a
  specialization: with keys on, the match's `PartialMatch` key gets the
  token's row, with the same facts (`shl<T, void_t<decltype(val<T>() <<
  val<T>())>>` matched by `shl<a::X>`: `'<<' -> a::operator<<
  key=partial:shl@...<a::X, void> how=adl`), and the key's root holds
  the operator call with its callee.
- **Reached.** For an instantiated specialization a row exists exactly
  when the instantiation reached the token. A discarded `if
  constexpr` branch ([stmt.if]/2) is never reached and has none; a
  template never instantiated has the entry and its set only.
- **Folds.** Each operator token of a fold-expression
  ([expr.prim.fold]/1) is an entry (a binary fold's two tokens, two
  entries, `PatternNode::Oper` slots 0 and 1). The expansion
  ([temp.variadic]/11) applies the operator once per element pair;
  rows are kept once by content (§18.9.1), so a specialization has one
  row per distinct resolution: `sum(s, 1)` and `sum(s, s, s)` one
  each, a heterogeneous pack a row per operator function plus a
  `(builtin)` row for its built-in pairs. An expansion that applies no
  operator (an empty pack of `&&`, `||` or `,`, [temp.variadic]/12; a
  single element; an init with an empty pack) still reached the token
  and gets a `(builtin)` row, so that "a row exists exactly when the
  token was reached" holds for folds too (the design's "no row" for
  this case is replaced).
- **`->` chains.** `t->m` with a type-dependent `t` is an entry at
  `->`. A specialization whose `t` is a class applies `operator->`
  repeatedly ([over.ref]/1, [over.match.oper]/2): one row per
  `operator->`, pushed in application order (the dump sorts them, the
  API `specs_of` keeps the order). A pointer `t` gets one `(builtin)`
  row. An erroneous result records nothing.
- **The `(` rule.** A `DEPENDENT` entry at `(` is made when the callee
  is not a function name (not an `UnresolvedLookupExpr`,
  `UnresolvedMemberExpr`, `DependentScopeDeclRefExpr`,
  `CXXDependentScopeMemberExpr`, nor a `DeclRefExpr` or `MemberExpr`
  naming a function or function template) and the call is
  type-dependent through the callee or an argument (`Less lt;
  lt(a, b)`, `less<>{}(a, b)`, `t(1)` in a template). Its rows name
  the `operator()` selected (a member template's specialization,
  `found=` the template), a surrogate call's conversion function
  ([over.call.object]/2), or `(builtin)` for a pointer to function.
  **Not covered** (WP-3080): `t.f(x)` and `T::f(x)` where `f` turns
  out to be a data member of class type in a specialization: its name's
  row names the data member, and the `operator()` it calls has no entry
  or row.

Measured on `<bits/stdc++.h>` (§18.13.8), the `SPEC_BUILTIN` rows
(5,984) are fewer than the new entries (17,691), so the rows are kept
and the design's fallback (one entry flag `BUILTIN_IN_SOME_SPEC`) is
not used.

**New and delete (stage 6c, WP-2911).** The `new` keyword of a
new-expression (range the keyword) names the allocation function it
selected ([expr.new]/12: looked up in the scope of the allocated class,
or of an array's element class, then in the global scope; `::new` the
global scope only), and the `delete` keyword of a delete-expression
(`delete[]` one entry over its three tokens, `delete [ ]` as written)
the deallocation function ([expr.delete]/9-11: the usual, sized,
aligned or destroying form). `how` is `qualified` (a lookup in a named
scope, not the scope walk); `::new` and `::delete` have qualifier
`GLOBAL` with the `::` as lead (§18.11.2). The implicitly declared
global replaceable functions ([basic.stc.dynamic.general]/2) and those
of `<new>` are functions like any other; an allocation function
template's specialization (`template <class A> void *operator
new(size_t, A &)`) has `found=` the template. The entry of `delete p`
names the deallocation function the lookup in the static type's scope
selects ([expr.delete]/9-10); under a virtual destructor the call may
reach another (the one found at the dynamic type's destructor), so a
client must not read it as "the function called". The deallocation
function a new-expression calls if the initialization throws
([expr.new]/27), the destructor a `delete` calls and a deleting
destructor's own lookup have no token of their own: no entry. Not yet
(follow-up): a class-scope allocation function found through a
using-declaration (`using B::operator new;`) has `found` empty, not
the using-shadow (the new-expression keeps the function only).

A new-expression whose allocated type (including a placeholder `auto`
deduced from a dependent initializer), array bound, or placement
argument is dependent — specifically, a dependent allocated type, a
dependent array bound, or a type-dependent or unexpanded-pack placement
argument (WP-3902, matching clang `BuildCXXNew`) — and a
delete-expression whose operand is type-dependent ([temp.dep.expr]/3),
select nothing at the definition: a `DEPENDENT` entry with no found set
(nothing is looked up at the definition) and the pattern node
`PatternNode::Oper(e, 0)` of the expression. Each specialization that
reaches it has a row naming the function selected, `how=qualified`
(`spec=make<C>` names `C::operator new`, `spec=make<int>` the global
one). A specialization of a dependent one that selected no function
would get a `SPEC_BUILTIN` row; every valid specialization selects one
(the global functions count), so none is expected in practice. Any other
new- or delete-expression in a template — including `new int` and a
new-expression whose allocated type and array bound are non-dependent
and whose placement arguments have no type-dependent or unexpanded-pack
operands (even if the initializer is dependent or a placement argument
is value-dependent) — is resolved at the definition and has no
per-specialization rows. This includes class template argument deduction
from a value-dependent argument of fixed type (`new H2(N)` with
`template<int N>`) when deduction resolves the allocated type. The
definition-time allocation row covers each instantiation (WP-4182).

**Await-expressions (stage 6c, WP-2911, WP-3790, WP-3791).** The
`co_await` keyword of `co_await e` names the `operator co_await` applied
([expr.await]/3.3: a member, `how=member`, carrying the awaitable's
non-member ADL set per WP-3791; or a non-member found by unqualified
lookup, by argument-dependent lookup alone `how=adl`, or by both
`how=both`, with its associated ADL set) to the operand or to the result
of the promise's `await_transform` ([expr.await]/3.2). The associated
ADL set is always computed on the awaitable — the operand after
`await_transform` when the promise has one, before any `operator co_await`
conversion — matching [over.match.oper]/1 and [expr.await]/3.3. When no
`operator co_await` applies (the awaitable is its own awaiter), the
`co_await` keyword gets a `REF_BUILTIN` entry (`how=builtin`, dumped
`(builtin)`) carrying the awaitable's associated ADL set, matching the
built-in forms of other operators (WP-3701) and the token-less
`OperatorCoAwait` row (§18.15). The calls of `await_transform`,
`await_ready`, `await_suspend`, `await_resume` and the promise's other
members, `co_yield` (which evaluates `co_await promise.yield_value(e)`
per [expr.yield]/1 without `await_transform`, invoking `yield_value` and
looking up `operator co_await` on its result) and the initial and final
suspend points ([dcl.fct.def.coroutine]/5, which invoke
`initial_suspend`/`final_suspend` and look up `operator co_await` on
their results) have no `co_await` token of their own and therefore have
no main-table or spec-table entry; their `promise-yield-value`,
`promise-initial-suspend`, `promise-final-suspend`, and implicit
`operator-co-await` selections (with their ADL sets) are recorded in
the token-less selections table (§18.15). In a coroutine template every
await-expression is a `DependentCoawaitExpr` (the promise is known only
per specialization): a `DEPENDENT` entry whose found set (and
template-definition using-directives, WP-3805) is taken from
`dependent_oper_candidates` (flag `ADL`), with the pattern node
`PatternNode::Oper(e, 0)`; each specialization that reaches it has a
row naming the `operator co_await` applied (with `how` and the
awaitable's associated ADL set, including for `how=member` per WP-3791),
or a `SPEC_BUILTIN` row (`how=builtin`) carrying the awaitable's
post-`await_transform` associated ADL set when none applies. A discarded
`if constexpr` branch has none, as for any dependent operator.

#### 18.13.7 Recording sites, `how` and the operator join

- **Sites.** Recorded from the parser sites that consumed the token,
  never from the sema actions (which also run for implicit calls and
  during instantiation): `parse_rhs` (binary operators, not `?:`),
  `parse_braced_rhs` (`a = {...}`), `parse_paren_list_rest` (each
  comma at its own token), the prefix unary operators, postfix `++`
  and `--`, subscripts and calls (with the closing token), `->`
  (after the member access is built), and the literal parsers
  (`parse_number`, `parse_char`, `parse_string_literal`). Each calls
  `Sema::note_written_operator`, `note_written_arrow` or
  `note_written_udl` (`kiln_sema::written_refs_oper`) with the
  expression it built, which read the facts from it (no sema side
  state): a `CXXOperatorCallExpr` at the token's location, a
  `CXXRewrittenBinaryOperator`, a surrogate `CallExpr` (its callee the
  object under a user-defined conversion), the `operator->` calls at
  the `->` inside the member access (also inside a failed access's
  recovery), a user-defined literal's call. Off, each site is one
  branch on `records_written_refs()` (the subscript and call sites
  build their operand list only when on).
- **Stage 6b sites.** The same parser sites make a dependent operator's
  entry (`note_written_operator`, `note_written_arrow`: a type-dependent
  expression is not resolved, so the entry, its found set from the
  expression's candidate set, and the pattern node
  `PatternNode::Oper(e, 0)` are recorded instead), and the two
  fold-expression sites of `parse_paren_rest_inner` call
  `note_written_fold` with the fold's operator tokens (slots 0 and 1).
  The rows are made by
  `Substituter::expr` and `Substituter::callee` after each rebuild
  (`note_written_spec_oper`, beside `note_written_spec_expr`) and by
  the fold expansion (`fold_combine` per application,
  `fold_applied_none` for an expansion applying none), all behind
  `has_pattern_nodes()`. During template-to-template transforms without
  a spec key (such as synthesizing an implicit or alias deduction guide
  under a `BuildingDeductionGuides` frame carrying a value-dependent
  `explicit(expr)`, WP-3794), still-dependent rebuilt expressions,
  operator nodes, and fold nodes preserve their `PatternNode` links so
  that each specialization formed later records its `SpecRef` row owned
  by that specialization (for constructor templates, conversion function
  templates, user/implicit/alias deduction guides, two-level member
  templates, and explicit specializations; deduced-but-unselected
  candidates follow §18.9.3: rows stay once deduction and
  `explicit(expr)` succeed, and are dropped on SFINAE failure). A
  condition that becomes non-dependent during alias-guide synthesis
  itself (for example, `explicit(V{} == V{})` on `G2(U, V) -> G2<U, V>`
  under `template <class U> using GA2 = G2<U, lib::A>`) records the
  resolved lookups under the alias template `GA2` during the transform
  (§18.9.2).
  Tests: `inst-explicit-bool`, `explicit_bool_spec_refs_and_alias_guide_link`,
  `alias_guide_explicit_bool_inside_fn_template_spec`,
  `explicit_bool_guides_and_specs_round_trip_through_pch`,
  `explicit_bool_guides_and_specs_round_trip_through_module_image`.
- **Stage 6c sites.** `parse_new_expr` and `parse_delete_expr`
  (`crates/kiln_parse/src/new_delete.rs`) call
  `Sema::note_written_new_delete` with the expression built, the
  keyword's range (through the `]` for `delete[]`) and the `::` of
  `::new` / `::delete`; the `co_await` site of the cast-expression
  parser calls `Sema::note_written_coawait`. The facts are read from the
  `CXXNewExpr` (`NewExtra::operator_new`), the `CXXDeleteExpr`
  (`operator_delete`) and the `CoawaitExpr` (its awaiter when it is an
  `operator co_await` call at the keyword, or `REF_BUILTIN` /
  `SPEC_BUILTIN` with the associated ADL set of `parts.common` peeled
  of temporary materialization — the post-`await_transform` awaitable —
  when none applies; WP-3790); the rows of the dependent
  ones come from the same `note_written_spec_oper` hook, which reads the
  rebuilt expressions the same way. Off, each site is one branch on
  `records_written_refs()`.
- **`how` and associated sets (WP-2920, WP-3701, WP-3789, WP-3791).**
  `member` when the function is a member (a member candidate,
  [over.match.oper]/3.1, [expr.await]/3.3; `operator[]`, `operator()`,
  `operator->`, a surrogate's conversion function). For every operator
  other than `=`, `[]`, `()` and `->` (including rewritten/reversed
  comparisons, the secondary comparison with zero of a rewritten `<=>`,
  compound assignment, unary operators, `->*`, and `co_await`),
  non-member candidates are still looked up with argument-dependent
  lookup ([over.match.oper]/3.2, [expr.await]/3.3), so a member row in
  both the main table and the per-specialization table carries that
  associated set (`Sema::adl_associated_set` on the unconverted
  operands, in clang's order rule). For `=`, `[]`, `()` (including
  surrogate calls) and `->`, only member candidates exist
  ([over.ass]/1, [over.sub]/1, [over.call]/1, [over.ref]/1): no
  non-member lookup runs, and the row carries no associated set
  (`None`). For a non-member operator call
  (including rewritten/reversed comparisons, where the operator name is
  the one actually looked up — `operator==` for a rewritten `!=`,
  `operator<=>` for a rewritten `<` — and `operator co_await`), the
  recording site re-runs `Sema::adl_lookup_explained` on the
  unconverted operands in both the main table and the per-specialization
  table (`[basic.lookup.argdep]/2`, `[over.match.oper]/3.2`): the parser
  supplies the operands as written to `note_written_operator`, and the
  substituter supplies the substituted unconverted operands to
  `note_written_spec_oper` and `note_written_spec_fold` (while
  `written_oper_unconverted` peels implicit conversions including
  implicit copy/move/converting `CXXConstructExpr`s for `operator
  co_await` and the secondary comparison of a rewritten `<=>`, leaving
  explicit `CXXTemporaryObjectExpr` / cast expressions and
  list-initializations intact), seeded with `lookup_operator_name` when
  `ExprFlags::ADL` is not set, or the entry's definition-context found
  set for a dependent operator row, setting `how=adl`, `how=both`
  (preserving `found=` and `udir=` from ordinary lookup), or
  `unqualified`, together with the associated set (`adl-ns=`,
  `adl-cls=`, `adl-enum=`, §18.7.4). For a selected built-in candidate
  on a class or enumeration operand (`REF_BUILTIN` on main entries,
  `SPEC_BUILTIN` on dependent rows), `how=builtin` and `adl_set` comes
  from the shared `Sema::adl_associated_set` on the same unconverted
  operands whenever non-member ADL ran (none for member-only `[]`, or
  for dependent specializations with only fundamental/pointer operands).
  User-defined literal lookup ([over.literal]/2, [lex.ext]) is
  unqualified only: never `how=both` and never an associated set.
  Re-running ADL runs only when `records_written_refs()` is on: with
  recording off each site remains one branch.
- **The operator join.** For every `CXXOperatorCallExpr` of the code
  as written (`for_each_written_expr`, instantiations left out) that is
  not type-dependent, whose callee names a function and whose location
  spells its operator (or is a rewritten comparison's), some entry of
  role `operator` with `range.lo` at that location names the callee's
  function. The calls with no token of their own are the exceptions
  (a range-for's, a defaulted comparison's body, the comma of a cast's
  parenthesized operand, whose call is at the `(`). Test
  `every_operator_use_joins_its_entries`
  (`crates/kiln_parse/tests/written_refs_accounting.rs`), over the
  same files as the name join (§18.11.1). Stage 6c adds: every
  new- and delete-expression of the code as written that selected a
  function has an `operator` entry naming it whose qualified name
  begins at the expression's location (`qualified_lo`: its `::`, else
  its keyword); an explicit `co_await`'s `operator co_await` call is a
  `CXXOperatorCallExpr` at the keyword and joins by the rule above,
  while the implicit ones (`co_yield`'s, the suspend points') are not
  at a `co_await` token and are exceptions.
- **Identifier accounting** (§18.8) is unchanged: operator tokens are
  not identifiers, and a ud-suffix is inside its literal token.

#### 18.13.8 Dump, carriage and cost

The dump (§18.6) prints `close=` after `tilde=` and `rewritten`,
`reversed` after `dep`:

```
31:4-31:5  operator  '[' -> lib::V::operator[]@11:8 close=31:6 in=use@30:6 how=member
30:5-30:6  operator  '<' -> operator<=>@20:3 in=use@25:6 rewritten
30:5-30:6  operator  '<' -> operator<@21:6 in=use@25:6 rewritten
33:5-33:7  operator  '==' -> operator==@23:6 in=use@25:6 rewritten reversed
44:6-44:8  ud-suffix  '_t' -> units::operator""_t<'1', '2', '3'>@21:36 found=units::operator""_t@21:36 in=use@38:6 udir=units@36:1
```

**Carriage.** The entries carry two new role values (validated by
`RefRole::from_u8`) and two flag bits; the leads gain the `close`
column (`RefLead` 16 to 20 bytes beside WP-2828's `spec`, a row only
for an entry with a `::`, a `~`, a specifier or a closing token),
validated to be on an `operator` entry, in the PCH section and as the
fifth word of the image's leads. PCH `FORMAT_VERSION` 164,
`IMAGE_VERSION` 88. Stage 6b (WP-2910) adds the pattern node
`PatternNode::Oper(e, slot)` (§18.9.4) to the snapshot's section and as
the image's node tag 3 (entry, expression, slot; a slot of 2 or more is
rejected), so a consumer's or importer's instantiations of a dependent
operator from the PCH or module record their rows: PCH
`FORMAT_VERSION` 168, `IMAGE_VERSION` 91. The flag `SPEC_BUILTIN` is a
`SpecRef::flags` bit and needs no new column. WP-3919 adds
`PatternNode::Template(n, loc)` to the snapshot's section (and
`WrittenKey::Template(n)` to the snapshotted written locations), and
carries both in the image by the dependent template name's carrier type
`nns::template name<>` (WP-1342): node tag 4 (entry, carrier type,
location) and written-location key tag 2 (the carrier type), each
validated to be such a carrier.
`Inputs/refs_pch.h` and `Inputs/refs_mod.cppm` end with an overloaded
`+`, a `[]` with its close and a ud-suffix, then a dependent `t + t`
and a fold `(t + ...)` the consumer instantiates, so `pch.refs` and
`module.refs` show them, their found sets and the consumer's rows
through the snapshot and the image and as text.

**Cost.** Measured on `<bits/stdc++.h>` (`-std=c++26 -fsyntax-only`).
With the table off nothing is recorded: the parser's sites test
`records_written_refs()` before building an operand list, total live
heap is byte-identical to before (42,928,651 bytes), the Oven's
counters (allocations, bytes, peaks, calls, memo hits; everything but
wall time) are identical on all 29 `bench/oven` programs (34,176
evaluations), and wall time is within run-to-run noise (median 11.48 s
before, 11.62 s after, interleaved, overlapping ranges; peak RSS equal
at about 108 MB). With the table on, the header adds 1,275 entries to
209,806 (+0.6%: 1,248 `operator`, 27 `ud-suffix`; 58 with a `close`,
94 `rewritten`), 39,768 bytes of live table (8,687,200 to 8,726,968)
and 0.08% of total live heap (51,615,851 to 51,655,619 bytes); the
`close` column adds a lead row only for `[]` and `()` entries. These
were measured before WP-2828's `spec` column; beside it a row is 20
bytes, so `close` also costs 4 bytes on each of the header's other
rows (704 rows, 2,816 bytes).

Stage 6b (WP-2910), measured the same way against its base (WP-2820's
tip). With the table off nothing new is recorded: the parser's fold
sites and `note_written_operator` test `records_written_refs()` first
and the substituter's and fold expansion's hooks test
`has_pattern_nodes()` (an empty map when off); the memory report is
byte-identical (total live heap 42,928,549 bytes); the Oven's counters
(everything but wall time) are identical on all 29 `bench/oven`
programs (16,612 report lines); CPU time is within run-to-run noise on
a loaded host (median 12.82 s before, 12.59 s after, 9 interleaved
rounds, ranges 10.99-16.82 s and 11.15-15.72 s; peak RSS equal at about
108 MB). With the table on, the header adds 17,691 dependent `operator`
entries to 211,081 (+8.4%; `=` 2,195, `*` 2,097, `(` 1,917, `==`
1,283, ...), 7,114 rows from the header's own instantiations (5,984
`SPEC_BUILTIN`, 1,130 naming a function, none unresolved), 2,083,196
bytes of live table (8,730,076 to 10,813,272: the entries, their
pattern nodes, found-set rows and the rows) and 4.0% of total live heap
(51,658,625 to 53,741,821 bytes). The `SPEC_BUILTIN` rows (5,984) are
fewer than the new entries (17,691): the rows are kept (§18.13.6).

Stage 6c (WP-2911), measured the same way against its base (WP-2910's
tip), with debug builds. With the table off nothing new is recorded:
`note_written_new_delete` and `note_written_coawait` test
`records_written_refs()` first and the substituter's hook tests
`has_pattern_nodes()`; the memory report is byte-identical (total live
heap 43,094,089 bytes); the Oven's counters (everything but wall time)
are identical on all 29 `bench/oven` programs (234 report lines, 16,583
evaluations); wall time is within run-to-run noise on a loaded host
(median 11.41 s before, 11.07 s after, 5 interleaved rounds). With
the table on, the header adds 151 entries (128 dependent, 23 naming a function; `new` 100, `delete` 23,
`delete[]` 28; no `co_await`, which the header does not use) and 55 rows
from its own instantiations (all naming a function, none
`SPEC_BUILTIN`, none unresolved): `written_refs` 228,772 to 228,923
items, 14,856 bytes of live table (10,569,108 to 10,583,964) and 0.03%
of total live heap (53,663,197 to 53,678,053 bytes). Nothing is
carried that the snapshot and the image did not already carry, so
neither `FORMAT_VERSION` nor `IMAGE_VERSION` moves.

#### 18.13.9 Tests

`crates/kiln_ast/src/written_refs.rs`
(`operator_entries_keep_their_close_and_flags`: roles round trip,
`close`, the flags' dump, `RefLead` 16 and `WrittenRef` 28 bytes),
`written_refs_carry.rs` and `crates/kiln_sema/src/bmi_image/refs.rs`
(closes round trip; a close on an entry that is no operator is
rejected), `crates/kiln_parse/tests/written_refs.rs`
(`ud_suffix_ranges_are_the_suffix_bytes`: the editable ranges in a
file, a macro argument, a macro body, from `##`, across a splice, with
a UCN, raw and prefixed strings; `operator_entries_through_the_api`),
`crates/kiln_parse/tests/written_refs_accounting.rs` (the operator
join; the UDL callee joins its `ud-suffix` entry), and
`tests/conformance/written_refs/`: `operators.cpp`,
`operators-provenance.cpp` (WP-2920, WP-3701),
`operators-spec-adl-unconverted.cpp` (WP-3789: per-specialization operator ADL sets computed on unconverted substituted operands across binary, converting-ctor, unary, compound assignment, rewritten/reversed comparisons, fold, built-in, explicit cast, ADL-only, and member-only forms),
`operators-member-adl.cpp` (WP-3791: member-operator non-member ADL sets across all operator categories in main and spec tables, and none on `=`, `[]`, `()`, `->`),
`operators-udir-class.cpp` (WP-3722: operator `udir=` inside classes declaring a member `operator@`, nested classes, member templates, dependent `SpecRef`/`SubstRef` rows, and control),
`operators-rewritten.cpp`, `operators-arrow.cpp`,
`operators-comma.cpp`, `operators-special.cpp`, `udl.cpp`,
`operators-macros.cpp`, `operators-requires.cpp`, `operators-errors.cpp`,
and the carriage goldens (`written_refs_carry.rs`:
`member_operator_adl_round_trips_through_pch_and_module_image`);
`operators-search.cpp`, `operators-search-cxx17.cpp` and
`operators-search-dependent.cpp` (WP-3849, §18.13.10: the names and
searches of `!=` (reduced from real code: `!=` rewritten to an
`operator==` ADL finds while ADL of `operator!=` finds nothing), `==`,
`<` through a member `<=>`, `<=>`, a member `+`, member-only `[]` and
`=`, a reversed candidate, a built-in `<` on enumerations, the same
forms at `-std=c++17` with no rewrite names, and a dependent `!=`'s
per-instantiation record with two specializations' full records),
`operators-search-rewrite-target.cpp` (the [over.match.oper]/4
`operator!=` searches: a reversed non-member `operator==`'s namespace,
a `!=` rewritten to a reversed member `operator==`'s class, and a
search that finds the `operator!=` keeping a reversed candidate out),
`operators-search-sfinae.cpp` (per-instantiation records of a
concept's `!=` that is not satisfied and of an expression-SFINAE
`decltype(a == b)` that is substituted out, neither with a row),
`operators-search-call.cpp` (`+conversions` on a surrogate call and an
`operator()` call, per-instantiation `()` and `[]`),
`crates/kiln_ast/src/written_refs_search.rs` (`names_per_operator`,
`records_rows_and_truncation`: the name table, interning, replace and
keep-first, off, truncation, `OperSearch` 20 bytes; `validity`: the
`is_valid` rules),
`written_refs_carry.rs` (`operator_searches_round_trip_and_are_validated`)
and `crates/kiln_sema/src/bmi_image/refs.rs`
(`operator_search_round_trip_and_validation`), plus the carriage goldens
(`pch.refs`, `module.refs`);
`tests/conformance/over.match.oper/adl-unconverted-derived-run.cpp` (WP-3789: runtime selection of non-member operators found only through a derived operand's namespace);
`tests/conformance/over.match.oper/member-oper-adl-derived-run.cpp` (WP-3791: runtime selection of non-member ADL operators beating base-class member operators);
`crates/kiln_parse/tests/written_refs.rs`
(`operator_provenance_and_builtin_entries_through_the_api`,
`spec_operator_adl_set_matches_main_on_unconverted_operands`,
`member_operator_adl_sets_and_no_entry_forms`).

Stage 6b (WP-2910): `crates/kiln_ast/src/written_refs.rs`
(`operator_nodes_and_builtin_rows`: an operator token's node apart from
its expression's, both fold slots, a built-in row kept once and apart
from an unresolved one), `written_refs_carry.rs`
(`operator_pattern_nodes_and_builtin_rows_round_trip`) and
`crates/kiln_sema/src/bmi_image/refs.rs` (the image's tag 3 round trips;
a slot of 2 and an expression past the bodies are rejected),
`crates/kiln_parse/tests/written_refs.rs`
(`dependent_operator_entries_through_the_api`: the found set, a
function row from the set and a built-in row, a `->` chain's rows in
application order, a binary fold's two entries),
`written_refs_accounting.rs` (§18.12.4 with the `SPEC_BUILTIN` and
member-operator exceptions), and `tests/conformance/written_refs/`:
`operators-dependent.cpp`, `operators-dependent-arrow.cpp`,
`operators-dependent-call.cpp`, `operators-fold.cpp`,
`operators-dependent-sfinae.cpp`, `operators-dependent-errors.cpp`
(each with an instantiation selecting a user operator, one selecting a
built-in, a template never instantiated and a discarded `if constexpr`
branch where the form allows), `found-operator.cpp`, and the carriage
goldens (`Inputs/refs_pch.h`, `Inputs/refs_mod.cppm`: a dependent
`t + t` and a fold the consumer instantiates).

Stage 6c (WP-2911): `crates/kiln_parse/tests/written_refs.rs`
(`alloc_entries_through_the_api`: a class's own and the global
functions, `how=qualified`, the range of `delete[]`, `::new`'s
`GLOBAL` qualifier and lead, a dependent `::new T`'s row),
`written_refs_accounting.rs` (the operator join over new- and
delete-expressions), and `tests/conformance/written_refs/`:
`operators-new-delete.cpp` (class-scope and global, `new[]` and
`delete[]`, `::new` and `::delete`, placement, an allocation function
template, sized, aligned and destroying deallocation, a virtual
destructor, an unevaluated operand), `operators-new-delete-dependent.cpp`
(rows for a class's and the global functions, `::new`, placement, a
value-dependent bound, a class template's members, a template never
instantiated, a discarded branch), `operators-coawait.cpp` (member and
non-member `operator co_await`, by ADL, none as `REF_BUILTIN`, through
`await_transform`, `co_yield`, and a coroutine template's rows with a
`(builtin)` one carrying its ADL set), `operators-coawait-adl.cpp`
(WP-3790: dependent and non-dependent `co_await` with and without
`await_transform`, member/ADL/both/plain `REF_BUILTIN`/`SPEC_BUILTIN`
rows and their post-`await_transform` ADL sets, plus `co_yield` and
suspend points in the token-less table),
`tests/conformance/expr.await/await-transform-operator-coawait-adl-run.cpp`
(`//@ expect: run`: verifies `operator co_await` ADL runs on the
`await_transform`/`yield_value` result rather than the pre-transform
operand), `crates/kiln_parse/tests/written_refs.rs`
(`coawait_builtin_and_spec_adl_through_the_api`),
`crates/kiln_driver/tests/written_refs_carry.rs`
(`coawait_adl_carries_through_pch_and_bmi_image`),
`operators-new-delete-errors.cpp`, and the carriage
goldens (`Inputs/refs_pch.h`, `Inputs/refs_mod.cppm`: a class's own
`new` and `delete`, `::new` and `::delete`, and a dependent
`delete new T` the consumer instantiates, through the snapshot and the
image). The entries reuse the role, qualifier, lead and pattern-node
shapes of stages 1 to 6b, so neither carriage changes (no
`FORMAT_VERSION` or `IMAGE_VERSION` bump).

#### 18.13.10 Operator name searches (WP-3849)

An `operator` row names the function overload resolution selected; it
did not say which operator names were searched to find the candidates.
That matters to a tool that moves declarations: in

```cpp
namespace acme { template <class T> constexpr bool operator!=(T&&, T&&) { return true; } }
namespace legacy { struct P { int v; }; constexpr bool operator==(const P& a, const P& b) { return a.v == b.v; } }
constexpr bool k() { return legacy::P{1} != legacy::P{1}; }
```

the `!=` is rewritten to `legacy::operator==` (`k()` is `false`), but
moving `legacy`'s declarations into `acme` makes argument-dependent
lookup of `operator!=` find the template, a non-rewritten candidate
that wins ([over.match.best.general]/2.8), and `k()` becomes `true`.
The row of the `!=` must therefore say that `operator!=` was searched
too, and that ADL found nothing for it in `legacy`.

**The names.** [over.match.oper]/3 forms the candidate sets of `@` from
the name `operator@`, and since C++20 for a binary comparison also from
its rewrite target (/3.4):

- `x != y`: `operator!=`, and `operator==` (the rewritten candidates
  of `x == y`, /3.4.3, and the reversed ones of `y == x`, /3.4.4);
- `x == y`: `operator==` (its reversed candidates `y == x`, /3.4.4);
- `x < y`, `x > y`, `x <= y`, `x >= y`: the operator, and
  `operator<=>` (`x <=> y`, /3.4.1, and the reversed `y <=> x`,
  /3.4.2);
- `x <=> y`: `operator<=>` (its reversed candidates, /3.4.2);
- every other operator, and every operator before C++20 or in a unary
  form: its own name only.

`search_names(op, rewrites)` returns the names in this order (slot 0
the operator, slot 1 its rewrite target); `search_reversible(name)` is
true for `operator==` and `operator<=>`.

**The searches.** Per name, four bits (`SEARCH_*`):

- `member` (`SEARCH_MEMBER`): the member candidates, a qualified lookup
  in the first operand's class ([over.match.oper]/3.1), done when it is
  a complete class (or one being defined): an enumeration or a scalar
  first operand has none;
- `member-rev` (`SEARCH_MEMBER_REVERSED`): for `operator==` and
  `operator<=>` from C++20, the member candidates of the reversed
  expression, a lookup in the second operand's class (/3.4.2, /3.4.4
  apply /3.1 to `y @ x`);
- `unqualified` (`SEARCH_UNQUALIFIED`): the unqualified lookup of the
  non-member candidates (/3.2, [basic.lookup.argdep]/1); in a template
  instantiation the definition context's result ([temp.dep.candidate]);
- `adl` (`SEARCH_ADL`): argument-dependent lookup of the non-member
  candidates (/3.2, [basic.lookup.argdep]/2-4), with the declarations it
  found.

`=`, `[]`, `()` and `->` have member candidates only ([over.ass]/1,
[over.sub]/1, [over.call]/1, [over.ref]/1): their names have `member`
alone (or no bit when the operand is no complete class).

**Conversion functions.** A call `o(args)` on an object of class type
also searches the conversion functions of the object's class (declared
in it or a base and not hidden) for surrogate call functions
([over.call.object]/2), whether `operator()` or a surrogate is
selected: the flag `SEARCH_CONVERSIONS` (`+conversions` in the dump),
set on `()` records with `member`. A surrogate's row names the
conversion function; its record is `operator()` with `member` and the
flag.

**Rewrite targets.** [over.match.oper]/4 (P2468): an `operator==`
candidate F of the rewritten form `x == y` of `x != y` (first operand
`x`, /3.4.3) or of the reversed form `y == x` of `x != y` and `x == y`
(first operand `y`, /3.4.4) is a rewrite target, and so a candidate of
that form, unless a search for `operator!=` in a scope S finds a
function that would correspond to F: S is the class of the first
operand when F is a member, else the innermost namespace of F. Adding
or removing such an `operator!=` in S can change the row (adding
`bool operator!=(A, B)` beside a reversed `R::operator==(A, B)` makes
`b == a` ill-formed). From C++20 a `!=` or `==` record carries these
searches: `ne_scopes`, the scopes searched (an interned scope set,
§18.7.4's pool: namespaces, then classes, no enumerations), and
`ne_found`, the `operator!=` declarations found there (a found set,
`how` `Qualified`, no flags; empty when none was). The scopes are, for
each first operand of a form above that is a complete class with
member `operator==` candidates, that class, and the innermost namespace
of every non-member `operator==` the operator's unqualified lookup (in
an instantiation, the dependent entry's definition-context found set,
§18.13.6) or argument-dependent lookup found. A class is searched by
class member lookup, a namespace for its own declarations (as
`should_add_reversed_eqeq` does). Both are absent when no `operator==`
candidate exists. The scopes are the union over the candidates (clang
searches per candidate), so they never miss one.

**Per instantiation.** A `DEPENDENT` entry (§18.13.6) resolves only in
its specializations, each of which has a row with its own record. An
instantiation that fails or is substituted out (a SFINAE context, a
constraint check, [temp.deduct.general]/8, [temp.constr.atomic]) leaves
no row, and keyed rows (§18.14) carry no record, so the entry's own
record has to cover it: `SEARCH_PER_INSTANTIATION` marks it, and its
`member`, `member-rev` (for a reversible name from C++20) and `adl` bits
(for an operator with non-member candidates), `SEARCH_CONVERSIONS` (for
`()`) and, for `operator==` from C++20, the [over.match.oper]/4
searches name the searches every instantiation runs with its own
operand types, in classes and namespaces the entry cannot list. Only
`unqualified` ran at the definition ([temp.dep.candidate]/1; its found
set is the entry's `def=` set). A consumer must treat a declaration of
any searched name in any scope as possibly changing the entry
(`static_assert(!Eq<M::D>)` with `Eq<T>` requiring `a != a` turns true
when `operator==(D, D)` is declared in `M`, though no row names `M`).

**The record.** `OperSearch { op: OverloadedOperator, mask: u8, flags:
u8, adl: [Option<FoundSetId>; 2], ne_scopes: Option<AdlSetId>,
ne_found: Option<FoundSetId> }`, 20 bytes: the operator as written (the
names derive from it), the bits of slot 0 in the low nibble and of slot
1 in the high nibble, the flags (`SEARCH_PER_INSTANTIATION`,
`SEARCH_CONVERSIONS`), per slot the found set (§18.12's pool, `how`
`Adl`, no flags; elements `decl` a first declaration, `found` the
using-shadow or other declaration ADL met when it differs) of what ADL
found, present exactly when `adl` is set on a record that is not per
instantiation (an empty set when it found nothing), and the
[over.match.oper]/4 searches. `OperSearch::new(op, mask)` builds a
record with nothing else. Records are interned (`OperSearchId`); two
sorted side tables map rows to them:

- `set_search(id, s)` gives an `operator` entry its record (replacing
  one it has); `search(id)` reads it;
- `set_spec_search(sid, s)` gives a per-specialization row its record
  (a row kept once by content keeps its first record, §18.9);
  `spec_search(sid)` reads it;
- `search_pool()`, `search_rows()`, `spec_search_rows()` for carriage.

Both are no-ops when the table is off. A truncation (§18.2) drops the
rows of the entries it drops and of their per-specialization rows.
`OperSearch::is_valid(nsets, nscopes)` checks a record: known flags;
bits only on a name the operator has; `member-rev` only on
`operator==` and `operator<=>`; a found set exactly with `adl`, and none
per instantiation; `SEARCH_CONVERSIONS` only on `()` with `member`;
`ne_scopes` and `ne_found` together, only on a record searching
`operator==` that is not per instantiation; ids in range.

**What gets one.** Every `operator` entry and row of an operator
expression that resolved (a function, a surrogate, a built-in
candidate; `REWRITTEN` and `REVERSED` ones with the written operator's
names), from `note_written_operator`, the `->` chain, `co_await`
(`operator co_await`: member and ADL, [over.await]/1, [expr.await]/3.2),
`note_written_spec_oper` and `note_written_spec_fold`. Every
`DEPENDENT` `operator` entry, member-only forms included, gets a
per-instantiation record (`unqualified` where its definition-context
candidate set exists); its specializations' rows have full records. A
rewritten relational operator's `operator<=>` call and comparison with
zero are one row of the written operator. Not recorded: `UNRESOLVED`
entries (overload resolution failed before a set existed, in code that
is ill-formed), `new`/`delete` (allocation function lookup is not an
operator expression, [expr.new]/12, [expr.delete]/7), keyed rows
(§18.14; their dependent entries' records cover them) and token-less
selections (§18.15).

**Where.** `written_oper_search(op, operands, loc, sel)` computes the
bits, then for a form with non-member candidates the associated set
once and, per name, `adl_lookup_in` over it, collecting every function
found; for the selected function's name it is the same run that
explains the row's `adl-*` provenance (§18.13.7, `adl_lookup_explained`
is `adl_associated_set` + `adl_lookup_in`), so no lookup runs twice.
`written_ne_searches(op, operands, def, adl_eq)` computes the
[over.match.oper]/4 scopes and finds from the first operands' classes,
the unqualified `operator==` candidates (`def`'s definition-context set
in an instantiation, else `lookup_operator_name` at the expression)
and the functions argument-dependent lookup of `operator==` found
(`adl_eq`). The surrogate and dependent records need no lookup.

**Not recorded.** Member lookup records whether it ran, not what it
found (the class is the operand's). Named unqualified calls `f(x)` do
not get a per-name argument-dependent found set or an "ADL applies" bit
on their entries yet (follow-up); their entries keep §18.7.4's
associated set and `how`.

**Dump.** After the provenance fields (`how=`, `udir=`, `adl-*`) and
before `def=`, per searched name:

```
search=operator<op>:<kind>[+<kind>...]
```

(`operator co_await` with its space) with kinds `member`, `member-rev`,
`unqualified`, `adl`, then `conversions` on `()`; `adl` is followed by
the declarations ADL found in parentheses, sorted, each `<decl>` or
`<decl>~<found>`, `()` when it found nothing. On a per-instantiation
record the kinds run at the definition come first and the others follow
as `per-instantiation(<kind>,...)` (`member`, `member-rev`, `adl`,
`conversions`, and `ne-search` for `operator==` from C++20). After the
names, the [over.match.oper]/4 searches:

```
ne-search=<scope>[,<scope>...]:(<decl>,...)
```

the scopes sorted (`::` for the global namespace), the `operator!=`
declarations found sorted as above. Per-specialization rows print
theirs after their own `adl-*` fields:

```
35:42-35:44  operator  '!=' -> legacy::operator==@28:16 in=k@35:16 rewritten how=adl adl-ns=legacy@24:11 adl-cls=legacy::P@25:8 search=operator!=:member+unqualified+adl() search=operator==:member+member-rev+unqualified+adl(legacy::operator==@28:16) ne-search=legacy@24:11:()
55:30-55:31  operator  '[' -> ord::O::operator[]@43:17 close=55:32 in=sub@55:15 how=member search=operator[]:member
84:27-84:28  operator  '<' -> (builtin) in=e1@84:16 how=builtin adl-ns=en@81:11 adl-enum=en::E@82:6 search=operator<:unqualified+adl() search=operator<=>:unqualified+adl()
24:73-24:75  operator  '!=' -> (dependent) in=ne@24:35 search=operator!=:unqualified+per-instantiation(member,adl) search=operator==:unqualified+per-instantiation(member,member-rev,adl,ne-search) def=1+adl
25:35-25:37  operator  '!=' -> N::B::operator==@22:8 in=t@25:6 rewritten reversed how=member adl-ns=N@19:11 adl-cls=N::A@20:8,N::B@21:8 search=operator!=:member+unqualified+adl() search=operator==:member+member-rev+unqualified+adl() ne-search=N::B@21:8:()
18:41-18:42  operator  '(' -> (dependent) close=18:43 in=c@18:24 search=operator():per-instantiation(member,conversions)
```

**Carriage.** The PCH section (`WrittenRefsSection`) carries
`search_pool`, `search_rows` and `spec_search_rows`; reading validates
the records (`is_valid`, each interned once, the index rebuilt) and the
rows (sorted, in range, on `operator` entries, a row's entry an
`operator` entry). PCH `FORMAT_VERSION` 213. The module image appends
three lists after the friend-head ranges: records `op | mask << 8 |
flags << 16, adl0, adl1, ne_scopes, ne_found` (`adl0`, `adl1` and
`ne_found` indexes into the image's found sets, shared with §18.12's,
`ne_scopes` into its scope sets, shared with §18.7.4's, or `NONE`),
entry rows `entry, record` and row rows `spec, record` (`spec` the
row's index in the image's rows); validation applies `is_valid`'s rules
to the words (a known operator and flags, bits of a name the operator
has, `member-rev` on a reversible name, a found set exactly with `adl`
and not per instantiation, conversions on `()` with `member`, the
`operator!=` searches together on an `operator==` search, in range),
rows sorted, of `operator` entries. A record of an
entry with a found declaration the image does not carry fails the
section (as its other words do); a row's is left out (as the row is).
The importer maps the found sets and records once each.
`IMAGE_VERSION` 117.

**Cost.** Measured on `<bits/stdc++.h>` (`-std=c++26 -fsyntax-only`,
debug builds). With the table off nothing is recorded (`set_search` and
`set_spec_search` return at once and every recording site runs only
when the table records): the `-fkiln-memory-report` output is
byte-identical to the base commit's (total live heap 43,754,412 bytes).
With the table on, 20,632 rows get a record (19,325 entries, 17,574 of
them dependent with per-instantiation records, and 1,307
per-specialization rows; 524 carry [over.match.oper]/4 searches, 425
the conversion-function flag) and the table's live bytes grow by
281,740 over the base commit (14,326,480 to 14,608,220, +2.0%; total
live heap 58,080,892 to 58,362,632, +0.49%): the interned records (20
bytes), the rows (8 bytes each), the found sets and the scope sets.
User CPU time stays within the noise of a loaded host (base commit, 5
interleaved rounds: off median 20.95 s, on 30.94 s; this change, 3
rounds on a quieter host: off median 14.22 s, on 19.95 s). The lookups
added when the table records: argument-dependent lookup of every
searched name of each resolved operator row, including rows that
select a member function and rows that select a built-in candidate
(before, only rows selecting a non-member function ran it, for the
selected name); and, for a `!=` or `==` row from C++20, the
[over.match.oper]/4 work: one unqualified lookup of `operator==` (main
entries; an instantiation reads its entry's definition-context set),
member lookups of `operator==` and `operator!=` in the first operands'
classes, and a namespace-local lookup of `operator!=` per scope. The
selected name's argument-dependent lookup still runs once.

### 18.14 Substitution keys (WP-3540)

A per-specialization row (§18.9) says what a dependent name resolved to
when a *specialization* was instantiated. Four substitutions of a
template pattern form no specialization of their own, and their rows
are keyed by the template today (§18.9.2): matching a class or variable
template partial specialization against a specialization's arguments
([temp.spec.partial.match]), checking associated constraints or a
concept-id for satisfaction ([temp.constr.constr]), substituting a
default template argument ([temp.param]/10) and substituting an alias
template's type-id ([temp.alias]/2). Tooling clients need, for each such
substitution that completed, what each dependent name of the pattern
bound to under it. The keyed table records that beside `specs()`, opt-in
under the table: `-fkiln-written-ref-keys` (driver),
`ParseOptions::written_ref_keys`, `FrontEndOptions::written_ref_keys`;
it implies `-fkiln-written-refs`.

The keyed table preserves the resolutions, row identities and dump lines
of `specs()`. With keys on, `SpecRef::was_unkeyed(kind)` marks an
alias, default-argument, constraint or non-type template parameter type
row recorded at least once without an owning key scope (WP-4480).
`SpecUnkeyedKind` names the four marks. The alias mark includes bound
rows of dependent expansions. Deduplication preserves the union of
marks. When a provisional template key is replaced by a concrete
specialization, the mark is removed.
A reader may use a mark as conservative evidence
that the keyed table does not cover all occurrences of that row.
A `DefaultArg` mark is a unit-level refusal for comparisons that require
complete binding evidence.
Completed alias substitutions, concrete defaults of class, variable and
alias templates, and concrete satisfaction checks are covered by their
own keys (WP-4479, WP-4481, WP-4483). A repeated substitution reuses the
coverage already committed for its identity. A semantic cache hit can
require a separate recording run if that coverage is missing.
If an incomplete key leaves a corresponding template-keyed alias row
outside that coverage, the verifier requires a mark for that substitution
kind at the occurrence. The census reports marked rows per kind, including
`nttp-type`.

Stage 0 (WP-3540) built the table, its key scopes, its carriage and its
dump. Stage 1 (WP-3541) opens the scopes of the first kind,
`PartialMatch`, and gives every key a root (§18.14.10). Each later stage
opens the scopes of one more kind at the sites of §18.14.3's table and
states which completed substitutions of that kind get a key.

#### 18.14.1 The key

`WrittenRefs::subst_keys()` yields the keys (`SubstKey`, 24 bytes, a
`size_of` unit test), in commit order (not part of the contract: compare
sorted):

| field | type | meaning |
|---|---|---|
| `kind` | `SubstKind` (1) | `PartialMatch` (1), `Satisfaction` (2), `DefaultArg` (3), `Alias` (4), `Deduction` (5) |
| `outcome` | `SubstOutcome` (1) | `Substituted` (1): matched, satisfied or substituted; `Unsatisfied` (2), on a `Satisfaction` key only: the check completed with the answer "not satisfied"; `Failed` (3) for a SFINAE failure on any other kind; `Rejected` (4) for a rejected function template deduction whose recorded steps substituted |
| `unaccounted` | `u16` (2) | saturating completeness-account count (`0..=0xFFFE`), or `0xFFFF` (`SUBST_NO_ACCOUNT`, read as `None` via `SubstKey::unaccounted()`) when no account is available (§18.14.11, WP-4245) |
| `template` | `DeclId` (4) | first declaration: the partial specialization; the concept or the constrained declaration as the satisfaction check gets it (a template, a partial specialization, a member of a class template specialization as itself); the template whose parameter has the default; the alias template; the function template |
| `args` | `ArgListId` (4) | the canonical arguments (`Types::canonical_args`): the specialization's being matched; the check's; the arguments before the defaulted parameter; the alias template's converted arguments; the arguments known at the deduction step |
| `extra` | `u32` (4) | `PartialMatch`: the deduced argument list (`SubstKey::deduced`, a payload); `DefaultArg`: the parameter (`SubstKey::parameter`); `Deduction`: its step, explicit count and parameter index (§18.14.12); else 0 |
| (rows) | `(u32, u32)` (8) | the key's run of rows: start and length, which may be 0 |

A key's **identity** is (kind, template, arguments, and the parameter of
a `DefaultArg` or the `extra` of a `Deduction`). The outcome and a
`PartialMatch`'s deduced list are payload. One identity has one key.
Keys generally use concrete arguments. Default and alias substitutions
can also record a completed definition-time run with dependent
arguments; a later concrete substitution records its own key. The rules
below govern completed substitutions, including those definition-time
runs. A satisfaction check that completes unsatisfied has outcome
`Unsatisfied`. §18.14.12 describes representation for failed or
rejected attempts.

**Which substitutions get a key.** The general rule, for every kind: a
completed substitution with concrete arguments whose pattern is
instantiation-dependent. A partial specialization's argument list always
names the partial's parameters, so for `PartialMatch` the rule is: every
match that completed has a key, whether or not a row was recorded under
it, and there is no test of the pattern's entries. A match **completed**
when deduction succeeded, the substituted argument list equals the
specialization's arguments ([temp.spec.partial.match]/2,
[temp.deduct.type]/1), the substitution did not fail and the partial
specialization's associated constraints are satisfied. Class and
variable template partial specializations are alike. For `PartialMatch`:
`template` is the partial specialization's first declaration, `args` the
specialization's canonical arguments, `extra` the deduced argument list.
A member partial specialization of a class template specialization
(the partial specialization instantiated with its enclosing class) is
keyed by that member of the specialization, as the match gets it.

For `Alias`, every completed substitution of a non-trivial alias
template's type-id with concrete arguments has a committed `Alias` key
(WP-4479). This includes aliases first expanded under a suspended
trial and then reused from the cache, member aliases of class template
specializations, aliases reached by a real instantiation, and nested
aliases. When instantiating the enclosing class already resolved a
dependent name in a member alias's type-id, the concrete alias key
records that binding from the exact enclosing specialization. It preserves
the written qualifier link and the substituted naming class and route.
An uncovered dependent type-member lookup with no outer binding, or an
outer binding whose route cannot be recorded, adds a key-scoped miss
(WP-4657). Other occurrences without an outer binding use the ordinary
region account. The specialization table indexes these rows by written
occurrence and exact specialization, so each key visits only the rows
relevant to its class.
A cache entry without a key does not stand in for a key. An alias is
trivial for this purpose when its recorded region proves it requires
neither a dependent lookup nor a nested substitution (§18.14.11). The
key uses the first declaration's written type-id and region when the
alias is redeclared. The differential verifier checks completed
semantic alias substitutions against the committed keys or the trivial
region proof.

A non-trivial alias substitution with dependent canonical arguments
opens an `Alias` scope if the template name is settled and no argument
names a template-template parameter, including inside a pack. It commits
only when its completeness account is zero, no buffered row is
`SUBST_DEPENDENT`, and it records a qualifying binding or a delegation
to a committed key. Its root uses the ordinary substitution's canonical
result (§18.14.10). A run that converts a dependent class-value argument
keeps its ordinary-row marks without a key. A dependent alias contributes
a delegation to its caller when it commits or its account is incomplete.
A withheld run can omit that edge only
when every entry in its region is accounted for. A cached result reuses
the type and replays its written rows and any complete withholding
decision. Without that decision, a committed key or a region proof of
triviality, the caller retains a delegation. The verifier repeats
recording when dependent arguments match a committed alias identity.
An uncovered binding on the repeat keeps its ordinary-row mark.
Bound ordinary rows of a completed run without a key retain or receive
the `Alias` mark, including when a memo replays those rows (WP-4658).
Equal ordinary rows from different expansions share one entry. Its
mark persists when any of those expansions leaves the binding unkeyed.

For `DefaultArg`, every completed substitution of a non-trivial
dependent default template argument of a class, variable or alias
template with concrete prior arguments has a committed key (WP-4481).
Both substitution and checking the resulting template argument must
succeed. The identity uses the canonical prior arguments and the
parameter that wrote the default. Later redeclarations that inherit it
reuse that key and its account. A default first supplied on a later
declaration uses that declaration's parameter (WP-4651). The root
contains the converted argument.
A region can establish that a default is trivial by the same proof used
for linked-trivial delegations (§18.14.11). Function template defaults
keep their specialization rows under §18.9.2. Existing key-to-key
delegation handling still applies (WP-4465). The differential verifier
checks successful concrete substitutions against their keys or the
trivial region proof.

An owning class, variable or alias template also opens a `DefaultArg`
scope when its default is substituted with dependent prior arguments.
A template-template parameter as the named template or as a prior
argument excludes this definition-time key. The key retains the same
identity fields and stores the canonical dependent prior arguments.
It describes the substitution at that use. A later concrete
substitution records its own key from the written default.

For `Satisfaction`, a completed non-trivial check of a concept or a
declaration's associated constraints records a key whether checked
directly or delegated by another key (WP-4483). Its identity is the first
declaration of the checked entity and the canonical displayed arguments.
For a partly failed concept-id mapping, each failed parameter has a null
argument slot, including a pack whose mapping failed. The key records the
remaining check and the calling key delegates to that identity (WP-4509).
When a default is substituted after an earlier argument failed, the
calling key records an unaccounted lookup gap. The default can look up
names in the mapped concept's frame before its Satisfaction key opens.
The gap stays on the key that maps the concept-id, including a nested
concept, and the ordinary specialization rows still record its lookups.
When a conversion substitutes a dependent non-type template parameter's
type with a full set of prior arguments, the calling key records that
type's dependent lookups as foreign rows (WP-4540). The argument
conversion checks coverage against the parameter's written type span
and charges an unaccounted miss if a required row or the span is
unavailable. Checking an omitted argument uses its DefaultArg key when
one exists and otherwise uses its caller's key for type substitution.
Alias template argument checking preserves the ordinary `nttp-type`
marks for the alias's independent region account and charges a caller
miss if the type has uncovered references. Substituting a dependent type
in a replayed partial concept-id mapping charges a miss on the mapping
key, including when a later slot fails after an omitted argument.
Function template deduction charges a conservative miss when a candidate's
dependent non-type parameter type may look up names. Its speculative
conversion records ordinary specialization evidence through the existing
deduction path.
With no owning key, an ordinary template-id conversion records its
specialization rows and their `nttp-type` marks.
For a non-trivial check, an unavailable target or target account makes
the delegation unlinked.
Checks with dependent levels or a translation-unit entity are outside this
contract. A successful substitution that evaluates
to false, or a substitution failure that settles an atom to false, can
produce an `Unsatisfied` key. A hard error produces no key. A carried cache
answer without a key or a linked-trivial proof is checked again. The
differential verifier checks completed answers for keys and atomic roots.

Read side: `subst_key(id)`, `subst_key_len()`, `subst_key_of(kind,
template, args, extra)` (the identity index), `subst_rows(id)` (the run,
contiguous), `subst_rows_of(entry)`, `subst_rows_naming(decl)` (as
`entity` or `found`), `subst_adl_set(row)`, `subst_keys_on()`,
`subst_keys_complete()` (§18.14.5). A `DefaultArg`'s parameter and a
`PartialMatch`'s deduced list are read through `SubstKey::parameter()`
and `SubstKey::deduced()`; the partial specialization's primary template
through `Ast::partial_spec_info(key.template)`; the key's root through
`subst_root(id)` (§18.14.10).

#### 18.14.2 The row

`subst_rows(key)` yields the key's rows (`SubstRef`, 28 bytes, a
`size_of` unit test): a `SpecRef` (§18.9.1) without `spec`, with the
same fields and meanings.

A keyed row carries what a per-specialization row (§18.9.1) carries:
the pattern's entry (`entry`); the entity the name denotes under the key
(`entity`), with `found` when lookup found something else; for an
unqualified call the lookup facts of the key's substitution, `how` and
the associated set (`adl`), the definition-time found set being the
entry's (`found_at_definition(entry)`, §18.12) and the row one selection
from it (§18.12.4); `udir`; `naming_class` (the lookup-context class of a
resolved `Member` or `Qualified` class lookup, canonical first
declaration, §18.9.1); and, for an entry that was substituted and
is still dependent, `SUBST_DEPENDENT` with no entity.

`flags` holds `SpecRef::flags`' bits and two of its own, in bits
`SpecRef` does not use:

- `SUBST_DEPENDENT` (1): the entry was substituted under the key and is
  still dependent; its name is resolved by a later substitution. No
  entity, `how` `None`.
- `SUBST_EXPANDED` (64): the row's entry is not written in the key's own
  template. It was reached through an alias template-id that the key's
  pattern keeps only as its expansion ([temp.alias]/2). The table notes
  the pattern nodes so reached (`expanded_nodes`, filled only with keys
  on): a node a rebuild leaves dependent while the innermost frame is an
  alias template's, or one rebuilt from such a node. A row made from one
  gets the flag unless its key is the `Alias` key of the template that
  holds the entry.

Under a key, an entry has a row when its name bound during the key's
substitution; an entry the substitution did not reach, or whose name
did not bind, has none. A non-expanded keyed row qualifies to bind its
pattern entry for close accounting (§18.14.11) when `entity.is_some()` or
its flags include `SPEC_BUILTIN`, `SUBST_DEPENDENT`, or `REF_UNRESOLVED`.
A name that resolves to nothing fails the substitution (§18.14.3), so a
committed key can carry an unresolved row (`entity: None`,
`REF_UNRESOLVED`, printed `(unresolved)`) for a failed attempt
(§18.14.12), an unsatisfied atomic constraint, or a failing name written
in a requirement or requires-parameter. A failing requirement evaluates the
`requires`-expression to `false` without failing the enclosing
substitution, and requirements after the first failing requirement are
never reached and stay rowless (WP-4254). When a found variable
template's template-id fails to specialize inside a requirement, it
likewise records `(unresolved)` on that variable template entry, following
the convention for failed calls; when a qualifier names a non-class, the
bound qualifier prefix is recorded and the terminal name is marked
`(unresolved)` per the same convention. Return-type-requirement
type-constraint arguments (`{ x } -> C<args>`) substitute under a
`RequirementInstantiation` SFINAE frame, so non-name failures (such as
`void&` or `int&*`) settle the requirement without poisoning the key while
name failures follow the requirement rules above. Fail-closed: sites that
fail inside a requirement without recording rows for their bound qualifier
prefix or failing name — such as a dependent template-template argument
(`TemplateName::DependentIdentifier`), a pseudo-destructor, a reflection
operand, a qualified member conversion-function-id, a member-qualifier
root relook, an implicit dependent member qualifier, an ambiguous
occurrence choice, or a bound qualifier prefix that still holds an
unsubstituted component (such as a member-rooted qualifier before relook)
— explicitly poison the enclosing key scope (when not in a pack-expansion
probe) so no incomplete key is committed, while requirements that fail
after all names resolve (such as wrong call arity, calling a data member,
private access, deleted constructors, or `sizeof` of a function type)
still commit their keys with complete rows.

#### 18.14.3 Key scopes

The substituter keeps a stack of **key scopes** (`Sema::key_scopes`,
transient, empty at rest and at a snapshot point), one per keyed
substitution in progress, each with a private row buffer
(`kiln_sema::written_keys`):

- **Opening** (`key_scope_open(kind, template, args, extra, payload)`), where
  the substitution's frame has its arguments. The scope is owned by the
  innermost instantiation frame (`InstFrame::key_scope`). It records
  (`Record`) unless its identity is already committed or already open
  further out (`Skip`: the outer run substitutes everything itself).
  With the sub-switch off it returns `None` after one bool test.
- **Attribution** (`Sema::written_row_keys`). A name resolved now has up
  to two row targets: the specialization `written_spec_key()` gives
  (§18.9.2, unchanged) and the key scope found by one walk from the
  innermost frame (`written_key_owner` in `written_keys.rs`): a lambda
  substitution (`FrameKind::LambdaSubstitution`), a structured binding's
  initializer (`FrameKind::BindingInit`), a requirement's instantiation
  (`FrameKind::RequirementInstantiation`), a template-template
  parameter ordering frame (`FrameKind::PartialOrderingTtp`, WP-4255),
  and a constraint substitution whose entity is a `RequiresExprBody`
  (nested requirements and requires-parameters, WP-4254) are transparent; a frame that owns a scope gives it; a constraint
  substitution continues outward only to the satisfaction check of the
  same entity; any other frame, every real instantiation included, ends
  the walk with none. When an explicit `spec_key` override
  (`WrittenRefs::spec_key()`) is active at stack depth `d`, the reverse
  walk stops and returns `None` as soon as frame index `i < d`; this
  cut-off keeps foreign template-template parameter heads (which install
  a `spec_key` override at their current stack depth) out of any
  enclosing `PartialMatch` key scope. `partial_occurrence_miss` and
  `missing_spec_row` (`written_specs.rs`) likewise look past
  `FrameKind::PartialOrderingTtp` frames when checking for an active
  `PartialSpecDeduction`. A nested real instantiation therefore records
  in `specs()` under its own specialization and nothing in the enclosing
  key. Every recording site of §18.9.4 and §18.13.7 builds the row once
  and gives it to each target. With no scope open the walk is one test
  of an empty stack.
- **Kept once.** A row equal to one already in the buffer is not added.
  An overload set resolved later (§18.9.4's deferred resolution) patches
  its buffered row while the scope is open; if the scope closed
  meanwhile the keyed half is dropped.
- **Failure inside.** Under a scope, a name that resolves to nothing (an
  unresolved name, a failed call, a substitution failure the table
  records nothing for, §18.9.3) normally poisons the scope. Requirements
  and failed `PartialMatch`, `Alias`, `DefaultArg`, and `Deduction`
  attempts can record unresolved keyed rows (§18.14.2, §18.14.12); failing
  sites that cannot record their failing name or qualifier prefix still
  poison the scope.
- **Closing** (`key_scope_close(id, completed)`), in stack order, where
  the outcome is known. The buffer is committed as the key's run, also
  when empty, when the substitution completed, the scope records, it is
  not poisoned and no error was diagnosed since the open. A discarded
  `PartialMatch`, `Alias`, `DefaultArg`, or `Deduction` substitution can
  also commit its buffer as a `Failed` or `Rejected` attempt key
  (§18.14.12). Other closes
  discard the buffer. A default scope with dependent prior arguments
  withholds its key if any buffered row is `SUBST_DEPENDENT` or if any
  region entry is silent (and always withholds on failure). These withheld
  defaults have their own parse-local count.
  The calling key delegates to a dependent child default after the child
  closes. It omits the edge only when the child withholds because it has
  `SUBST_DEPENDENT` rows and its completeness account is zero. A failed
  child or a child with an incomplete account keeps the edge.
  A dependent alias scope uses the complete-account
  and binding rules of §18.14.1.
  When a default substitution completes without committing, every
  template-keyed ordinary row that bound under the scope retains or
  receives the `DefaultArg` mark. Skipping key creation for a
  template-template parameter leaves the mark on its bound rows.
  The same re-marking applies to concrete scopes that complete and
  discard their rows. A committed identity is kept once: later runs
  open `Skip`. Equal canonical prior arguments can yield different
  bindings in a repeated dependent default, for example when
  point-of-use ADL finds a better candidate. The verifier shadows
  these runs and compares their buffered bindings against the committed
  rows. In either mode, a bound ordinary row that the committed key
  does not cover receives the `DefaultArg` mark.
- **Suspended** (`key_scope_suspend`/`resume`): a check run inside a
  substitution that is not part of it records into no scope. A
  suspension is a depth: it silences the scopes open when it began (the
  scope stack's depth is remembered, nested suspensions keep the deepest);
  a scope opened during the suspension records as usual, so its key is
  not committed with rows missing.
- **The context of a scope.** For a row whose only target is a key scope,
  the declaration context the scope was opened in is the substitution's
  own, not a template pattern of its own (`written_ctx_dependent`); for
  a row with a specialization the test is §18.9.4's.

A key's outcome and rows are those of its first completed run, first in
translation order: the earliest point in the translation of the unit at
which the substitution is performed. Two parses of the same text
therefore give the same keys, outcomes and rows.

**`PartialMatch`** (stage 1). `deduce_partial` (`templ/order.rs`) opens
the scope after the deduced arguments are set on the deduction frame
(`set_frame_args(deduced)`), before `check_deduced_template_template_args`
(WP-4255), `check_deduced_partial_nttp_types`, and `partial_args_match`
substitute and compare the partial's template-template parameter heads,
dependent non-type parameter types, and arguments, and closes it exactly
once on every path after the open: with `completed` false when the
template-template parameter check, non-type parameter type check,
argument comparison, substitution, or constraint check fails; true
otherwise. The scope outlives the deduction frame: the frame is popped
before the partial's associated constraints are checked, and the
constraint check runs while the scope is open but reaches no frame that
owns it, so the names of the partial's requires-clause have no
`PartialMatch` row (their satisfaction has its own `Satisfaction` key).
Partial ordering ([temp.spec.partial.order]) substitutes
and deduces again without an instantiation frame of its own: it runs
suspended and records nothing. A repeated match of one (partial
specialization, arguments) opens `Skip`.

**Template-template parameter heads** (WP-4255). When
`ttp_nttp_type` (`templ/ttarg.rs`) or `ttp22_nttp_type`
(`templ/ttarg22.rs`) substitutes a dependent non-type parameter type of
a template-template parameter, it finds `assoc` (the innermost
`LevelMode::Substitute` level's associated declaration) and checks
`is_active_partial_deduction(assoc)` (true when the innermost
non-`PartialOrderingTtp` frame is `FrameKind::PartialSpecDeduction` for
`assoc`):
- For the active partial specialization's own template-template
  parameter head (`in_own_partial`), it does not call `set_spec_key`
  (avoiding leaked template-level `spec=` rows and leaving
  `written_key_owner`'s `spec_key` depth cut-off inactive), substitutes
  inside `in_template_context(partial, ...)` with
  `access_ctx = Some(partial)`, `final_subst = true`, and
  `WrittenScope { side: WrittenSide::Before, bound: at, .. }` (bounded
  at the non-type parameter's declaration location `at` so repeated
  identical dependent types resolve their exact written occurrences in
  order), and walks through any `FrameKind::PartialOrderingTtp` frames
  into the owning `PartialMatch` key scope.
- For a foreign template's template-template parameter head
  (`!in_own_partial`, e.g. `Foo<T, IntHolder>` inside another partial
  specialization's argument list), it installs
  `set_spec_key(Some((depth, prior_arg_spec_key(d, assoc))))` at the
  current stack depth `depth` and substitutes under
  `WrittenScope::Before` bounded at `at`; the `i < d` cut-off in
  `written_key_owner` keeps those rows isolated from any enclosing
  `PartialMatch` key scope so they stay attributed to the foreign
  template (`spec=Foo`).

Class and variable partial specializations substitute their written
argument list with an occurrence scope bounded by the template-id
(WP-4193). The substitution consumes repeated occurrences of an
interned dependent type in token expansion order, including types written
inside expression arguments or supplied by a macro body or argument
(WP-4456). Each copy of a repeated macro argument has its own
occurrence. A spelling in the body, base list or requires-clause cannot
supply an argument's row. The scope leaves the key's argument roots and
the body's separate `specs()` rows intact. Substitution uses the same
scope to select locations for implicit instantiation with or without
written-reference recording (WP-4646). PCH snapshots and declaration
images carry the bound in both modes. With recording on, a missing
occurrence still yields the §18.9.1 miss when the match succeeds.

Where each kind's scope opens and closes:

| kind | open | completed |
|---|---|---|
| `PartialMatch` | after the deduced arguments are set in `deduce_partial` (`templ/order.rs`), before `check_deduced_template_template_args`, `check_deduced_partial_nttp_types`, and `partial_args_match` | the deduced template-template parameter checks, non-type parameter type checks, and substituted arguments match the specialization's with no substitution failure, and the partial's constraints are satisfied |
| `Satisfaction` | after the check's arguments are set in `satisfy` (`templ/concepts/sat.rs`), including concrete partial mappings. Checks with dependent levels, translation-unit and requires-expression body entities, or unexpanded packs in the displayed arguments open no key | the check produced an answer, satisfied or not |
| `DefaultArg` | in `default_template_arg_in` (`templ/args.rs`), for a non-trivial dependent default with concrete prior arguments in a class, variable or alias template, or for an existing delegation | substituted and converted |
| `Alias` | after the alias template's frame is pushed in `alias_template_type` (`templ/class.rs`), arguments not dependent | the type-id substituted |
| `Deduction` | lazily on the first SFINAE frame in `deduce_spec` (`templ/deduce_call.rs`) for a written `FunctionTemplate`, detached between frames and closed when deduction ends | commits nothing on success (`Succeeded`); discarded attempts commit `Failed` or `Rejected` (§18.14.12) |

#### 18.14.4 Row order

`subst_rows(key)` is in the order the key's own substitution reached the
names, an atomic constraint answered from the cache contributing its
rows at the atom's position in the order its evaluation recorded them.
A key's root (§18.14.10) follows the order of the written arguments or,
for satisfaction, the order of the atoms of the associated constraints.
The order depends on the key's pattern and arguments only: not on other
keys, not on the order of instantiations, not on which answers came from
a cache. (A buffer holds one key's rows in recording order.) The order
*of keys* is commit order and is not part of the contract.

#### 18.14.5 Rollback, carriage and gaps

**Rollback.** `WrittenRefs::truncate` drops a whole key if rollback
drops the key's region or the region of its template, or an entry in
its rows, failure point, not-reached list or reach-short list. The remaining
keys keep their order and are found again by identity. Their rows,
root spans and slots, and account data are compacted. Expanded nodes
of dropped entries also go. An edge to a removed attempt stays in
its caller and charges one if it was previously accounted (§18.14.12).
No key is committed inside a tentative parse that is then rolled back
past its template (debug-asserted).

**PCH snapshot.** The section (§18.10.1) carries `keys_on` (whether the
producer recorded keys), the keys and rows as they are, the roots (one
span per key and the slots; whole arenas are carried, so a root's nodes
are there), account and attempt fields, and the expanded nodes
(sorted). The identity index is rebuilt. An invalid restore includes
key runs that fail to tile the rows in order, a repeated identity, an
outcome incompatible with its kind (§18.14 and §18.14.12), a row with
an out-of-range or non-`DEPENDENT` entry, an out-of-range set or an
expanded node outside the pattern. Each key needs one root span.
Those spans must tile the slots in key order, and every slot tag must
be known. A `PartialMatch` root has `Args` slots followed by `Type`
or `NotReached` slots, with `Failed` also allowed on a failed match.
A `Deduction` root is empty and its key has a numeric account.
Typed ids are checked against the restored arenas. `extra` is a
parameter declaration for `DefaultArg`, zero or a deduced argument
list for `PartialMatch`, the encoded step, count and index for
`Deduction`, and zero for the other kinds. A slot's argument list,
expression or type must be in range and its unused payload zero.
The failure point and after-failure suffix are checked as in §18.14.12.
A key is carried as a whole, including its rows and root.
A consumer without keys drops what was carried;
a consumer with keys continues the prefix's keys (their ids kept, the
main file's appended). WP-4246 advances the snapshot format so a prefix
with earlier partial match roots is replayed with the NTTP type slots.

**Module images.** The `refs` section (spec/modules.md §11.11) carries
`keys_on`, the keys (kind, outcome, template record, arguments,
`extra`, root slots, account and attempt fields) and their rows, under the
rules of `specs`, and the counts of the keys it left out. A key is
carried with its rows and its root, or not at all: one whose template,
parameter, arguments, a row's entry, entity, set or using-directive, or
a root slot the image cannot carry is left out and counted. A root's
argument lists are written as a declaration's written arguments are
(sugar kept: an alias template-id with its arguments, a `decltype` with
its operand's expression), and its nodes are those the image reaches.
An importer that records keys maps each key and commits it (an identity
it already has is kept as it is); one it cannot map is counted with the
left-out ones. The matches the importer re-runs while it builds the
image's declarations are the unit's own: a scope opened meanwhile
commits nothing, so the image's key, with its rows and root, is the one
kept. Off, the section is skipped undecoded.

**Key gaps.** `WrittenRefs::unrecorded()` (§18.10.3) gains three variants,
listed only when the consumer records keys:

- `Unrecorded::PrefixKeys { files }`: the snapshot was made with the
  table but without keys. Nothing the prefix substituted has a key.
- `Unrecorded::ModuleKeys { module, files }`: the unit's image was made
  with the table but without keys.
- `Unrecorded::ModuleKeysLeftOut { module, keys, rows }`: the unit's
  image was made with keys and left `keys` keys out, holding `rows`
  rows.

`Prefix` and `Module` already imply the key gap and are not doubled.
The three do not fail a module unit's image (`Unrecorded::keys_only()`).
`subst_keys_complete()` is true when no gap of either kind is listed.

#### 18.14.6 The dump

With keys on, after an entry's `spec=` lines (§18.9.5), its keyed rows,
sorted and without duplicates, each printed as a `spec=` line with
`key=` in its place:

```
key=partial:can_swap@4:30<n::S, void>     the primary template's name, the partial specialization's position, the specialization's arguments
key=sat:Sw@3:28<n::S>
key=default:call@2:40<n::S>#1             #<parameter index>
key=alias:A@2:26<n::S>
```

`-> (dependent)` for a `SUBST_DEPENDENT` row, ` unsatisfied` after a row
of an `Unsatisfied` key and a trailing ` expanded` for `SUBST_EXPANDED`.
Key headers print canonical arguments, including defaulted class
template arguments. A default argument key uses the declaration that
writes the default as its source anchor. Other template keys use the
definition when available and choose a declaration by physical source
position otherwise. A partial-specialization scope includes both its
argument pattern and definition position. Template and function
parameters display their depth and index, including references within
expression arguments. A contract result uses the same name regardless
of its spelling. Resolved names include their semantic scope. Function
names include canonical parameter types and cv- and ref-qualifiers.
A function template also includes its pattern's return type, template
head and associated requires-clauses, and a specialization includes
its converted arguments.
Non-type arguments display their canonical types, and an argument pack
displays as `pack<...>...`. An unnamed tag identifies its first
declarator or enumerator when available. A closure identifies its owner
and numbered instance. An owner distinguishes repeated declarations in
the same scope by their ordinal. When the owner does not identify the
type, the header uses the written-reference position format, including
macro locations when applicable. Numbers for closures in default
arguments follow instantiation order. Enclosing template specializations
include their canonical arguments. A friend defined in a class carries the
defining class, including its canonical arguments in a specialization. The verifier checks that the printed headers of committed
keys are unique. Every key prints, after the entries,
in the `keys` block: one line
`keys  key=<...> rows=<n> unaccounted=<k>[ foreign=<f>]` (with
`unaccounted=?` when `unaccounted()` is `None`, `foreign=<f>` only when
non-zero, and ` unsatisfied` for an `Unsatisfied` key), then one line per
root slot, `keys  key=<...> root[<i>]=<text>`, in slot order. The blocks are sorted
by their key. A slot's text: an `Args` slot's elements as written, not
canonicalised (an alias template-id with its arguments, a `decltype`
with its operand), comma-separated, `<empty>` for none; `-` for
`NotReached`; `failed` for `Failed`; a type as written for `Type`; the
expression for `Expr`. An expression argument with a canonical profile
in a dependent alias root prints its template parameters by position.
A root's text has no source position.
The gaps print first, with §18.10.3's: `unrecorded  precompiled prefix
keys (<n> files)`, `unrecorded  module <key> keys (<main file's base
name>, <n> files)`, `unrecorded  module <key> keys left out (<k> keys,
<r> rows)`. With keys off the dump is byte-identical to the dump without
the keyed table, and with keys on it differs only by these lines.

```
22:59-22:61  operator  '<<' -> a::operator<<@15:5 key=partial:shl@22:27<a::X, void> how=adl
keys  key=partial:shl@22:27<a::X, void> rows=3 unaccounted=0
keys  key=partial:shl@22:27<a::X, void> root[0]=a::X
keys  key=partial:shl@22:27<a::X, void> root[1]=void_t<decltype(val<a::X>() << val<a::X>())>
```

#### 18.14.7 The switch and cost

Off (the table on, keys off), nothing is kept: the keyed table allocates
nothing (`subst_mem() == (0, 0)`), the memory report has no new row, and
every recording site pays one bool test or one test of the empty scope
stack. Fixed costs that exist whatever the switch: `InstFrame` grows by
4 bytes (frames are transient), the snapshot section by one byte and
three empty lengths, the image's section by one byte, two empty lengths
and two `u32` counts. The sub-switch is outside a precompiled header's
identity, like `-fkiln-written-refs`, and part of an implicit module's
cache key (`written-ref-keys`).

On, a key is 24 bytes plus its identity-index slot, a row 28 bytes. The
memory report's `written_refs.subst` row (count: keyed rows; bytes: keys,
rows, the identity index, the expanded nodes and the pending overload
sets) is shown only with keys on, and its bytes are not in the
`written_refs` row. Every stage that opens a kind's scopes reports that
row on `<bits/stdc++.h>`.

Roots (§18.14.10) are recorded exactly when keys are. On, a root is
one 8-byte span per key plus 12 bytes per slot; the memory report's
`written_refs.roots` row (count: slots; bytes: spans and slots) and
`written_refs.subst.not_completed` row (count: runs; no bytes) are shown
only with keys on. Off, the snapshot section grows by two empty lengths
and the image's key record by nothing (no key is carried).

Versions: PCH `FORMAT_VERSION` 184, `IMAGE_VERSION` 98 (stage 0); 276
and 200 (stage 1: the roots).

#### 18.14.8 Changes to `specs()`

A change that adds, removes or re-keys rows of `specs()` lists, with the
change, the new rows a `specs()` reader sees: per changed golden of
`tests/conformance/written_refs/`, the added and removed `spec=` lines,
and a one-line rule saying which names gain or lose rows. A change to
the keyed table alone shows the opposite: the `spec=` lines of the
whole corpus unchanged.

Stage 1 (`PartialMatch` keys and roots) changes the keyed table alone:
it adds no `specs()` row and removes none.

Turning keys on leaves the main entries and specialization rows
unchanged. A partial-specialization match with no ordinary row owner may
replace its `SpecMiss` with a keyed row for the same resolution or a miss
on its `PartialMatch` key (§18.14.11). A lookup with an ordinary row
owner retains its `SpecMiss` even if a substitution key counts it.

With keys enabled, a bound row owned by a dependent alias expansion
carries the `Alias` mark when the expansion has no key (WP-4658). A
written name that already binds in the alias definition keeps its
ordinary definition row.

**WP-4255 and WP-4256** (both keep `specs()` identical with keys on and
keys off):

- **Rule (WP-4255):** Dependent names in a partial specialization's own
  template-template parameter head lose their leaked template-level
  `spec=<partial>` rows (recording keyed `PartialMatch` rows instead,
  while foreign templates' template-template parameter heads keep their
  `spec=<foreign>` rows).
- **Rule (WP-4256):** Dependent field designators (`RefRole::Designator`)
  resolved (or failing with a hard non-SFINAE error) during template
  instantiation gain `specs()` rows under the enclosing specialization
  key.
- Changed existing goldens:
  - `tests/conformance/written_refs/decl-dependent.refs` (WP-4256):
    - added `23:58-23:63  designator  'width' -> Shape<int>::width@21:5 spec=make<int>@23:29`
  - `tests/conformance/written_refs/subst-account-surface.refs` (WP-4255):
    - removed `48:42-48:43  type  'X' -> S::X@14:10 spec=PTtp@49:8`
- New goldens:
  - `tests/conformance/written_refs/subst-partial-designator.refs` (WP-4256):
    - added `62:43-62:44  designator  'a' -> Agg::a@15:7 spec=PReq@62:64`
    - added `62:50-62:51  expr  'k' -> S::k@29:24 spec=PReq@62:64`
    - added `91:48-91:49  designator  'a' -> Agg::a@15:7 spec=dep_fn<Agg>@91:22`
  - `tests/conformance/written_refs/subst-partial-ttp-params.refs` (WP-4255, foreign template `Foo` isolated from `PForeign`):
    - added `62:42-62:43  nns  'X' -> S::X@10:10 spec=Foo@63:8`
    - added `62:54-62:55  nns  'Z' -> S::X::Z@11:31 spec=Foo@63:8`
    - added `62:62-62:66  type  'type' -> S::X::Z<int>::type@12:13 spec=Foo@63:8`

#### 18.14.9 Tests

`crates/kiln_ast/src/written_refs_subst.rs` (both sizes; a commit makes
one contiguous run, an empty run is a key between two keys and as the
last, an identity is committed once and a `PartialMatch`'s deduced list
is no part of it; truncation drops whole keys; keys off allocates
nothing and has no memory row; the gaps), `written_refs_carry.rs` (keys,
rows and expanded nodes round trip through the section and the index is
rebuilt; each validation; a consumer without keys keeps none; a section
made without keys is `PrefixKeys`), `crates/kiln_sema/src/written_keys.rs`
(the scope API driven directly: a completed close commits, with rows and
without; nothing on failure, on poison, on an error diagnosed inside;
`Skip` for a committed and for a re-entrant identity; kept once;
suspended scopes record nothing; the innermost frame decides),
`crates/kiln_sema/src/bmi_image/refs.rs` (keys round trip, every
validation, a unit without keys), `crates/kiln_parse/tests/written_refs.rs`
(keys off allocates nothing after a parse; keys on, the same dump and a
`written_refs.subst` row of 0 rows) and
`crates/kiln_driver/tests/written_refs_carry.rs` (every compiling file of
`tests/conformance/written_refs/` dumps the same with the sub-switch; a
snapshot made without keys is a `PrefixKeys` gap and one made with keys
is none; a module unit compiled without keys is a `ModuleKeys` gap and
one compiled with them is none).

Stage 1 adds: in `written_refs_subst.rs`, the slot size, roots committed
with their keys (an empty root, a refused commit, truncation) and the
not-completed counts; in `written_refs_carry.rs`, roots round trip with
every tag and each root validation; in `written_keys.rs`, suspension as
a depth and a root committed with its key; in `bmi_image/refs.rs`, roots
round trip and each root validation; in
`crates/kiln_parse/tests/written_refs.rs`, a `PartialMatch` key through
the API (its rows, partial specialization, arguments, deduced list and
a root slot reaching the call, both orders), roots reaching an operator
and a constructor, a match inside a template definition and a generic
lambda's closure; in `crates/kiln_driver/tests/written_refs_carry.rs`, a
snapshot made without keys over a prefix with partial matches; and the
`subst-partial-*` files of `tests/conformance/written_refs/` (ADL,
operators, a constructor, qualified names, two matching partials, a
constrained partial, a non-match, zero-row keys, an empty pack, a
variable template, nested matches, a match in a template, a generic
lambda, both use orders, keys off, a PCH and a module image and
replay).

#### 18.14.10 Roots

A key's rows say what each written name of the pattern bound to. A
substitution also makes selections no written name has a row for: an
operator's function, a constructor, a conversion. A **root** is a handle
on what the key's substitution built, so a reader can walk the built
nodes and see every selection. `WrittenRefs::subst_root(id)` gives the
key's root: a slice of `RootSlot`s (12 bytes, a `size_of` unit test).

| tag | `RootTag` | holds |
|---|---|---|
| 0 | `NotReached` | nothing: the substitution did not reach this part |
| 1 | `Failed` | nothing: this part failed (a kind that completes with one) |
| 2 | `Expr` | an `ExprId` (`RootSlot::expr`, `as_expr`) |
| 3 | `Type` | a `QualType` (`RootSlot::ty`, `as_type`) |
| 4 | `Args` | an `ArgListId` (`RootSlot::args`, `as_args`) |

`RootTag` is non-exhaustive. A key always has its root. Its slots follow
the key's pattern and the order of any substituted parameter pack elements.

| kind | slots |
|---|---|
| `PartialMatch` | `Args` slots for the partial specialization's written arguments in order, followed by its non-type parameter type slots in template-head order (WP-4246) |
| `Alias` | one `Type` slot holding the aliased type substituted with canonical arguments in every Clang compatibility mode (§18.14.1, WP-4482) |
| `DefaultArg` | one `Args` slot holding the substituted and converted argument (WP-4465) |
| `Satisfaction` | one `Expr` slot per atomic constraint in checking order, `Failed` when its substitution fails, or `NotReached` when short-circuited |

A partial match's argument slots cover each written argument. A written
pack group is read element by element, and a single pack expansion's slot
holds all its elements in order, possibly none. A bare non-type template
parameter's argument slot holds the deduced value. Each remaining argument
slot holds the substituted argument.

The following `Type` slots hold the substituted non-type template
parameter types before parameter adjustment. A parameter whose type is
not substituted has `NotReached`. An expanded parameter type pack has
one `Type` slot per substituted element, or `NotReached` for an empty
expansion. A committed failed match records the slots it reached and
uses `Failed` for a slot whose substitution failed and `NotReached`
for slots it skipped.

A concept-id occupies one atom slot in the calling key. If its partial
mapping led to a completed check, that slot holds the resulting boolean
and the delegated key holds the checked concept's individual atom slots.
A failed mapping parameter only fails the atoms that need it.

What a reader may rely on: a root's nodes are built by the same builders
as an instantiated body's; the names and calls in them are resolved (no
unresolved lookup node in a root reached from concrete arguments, also
when the match is triggered inside a template definition). The recorded
satisfaction expressions are the operands evaluated to settle each atom.
The operands of a partial match are unevaluated. A generic lambda's closure type is
a valid declaration, reachable from the root. A root is built from the
canonical deduced arguments, so it holds nothing of how any use spelled
its arguments; it keeps the partial specialization's own sugar (an alias
template-id with its written arguments, a `decltype` with its operand).
A concrete alias root likewise keeps types and expressions written in
the alias's type-id. A definition-time alias root takes the canonical
type of the ordinary result. Producing that root does not re-substitute
dependent arguments such as a requires-expression. The ordinary alias
specialization retains the argument sugar of its compatibility mode.
The root of a key is that of its first completed run (§18.14.3).

#### 18.14.11 Completeness account (WP-4245)

A committed key carries a checkable completeness account so a downstream
consumer can fail closed whenever any dependent name or sub-substitution
reached by the match is not covered (`SubstKey::unaccounted() -> Option<u16>`).
Over-reporting is acceptable; under-reporting is a defect.

- **Parse-time regions (`RegionSpan`, `RegionPart`).** With
  `-fkiln-written-ref-keys` on, the parser records contiguous entry-id spans
  `[lo, hi)` per written template pattern (`Args`, `NttpType`, `TtpParams`,
  `AliasType`, `DefaultArg`, `Constraint`). Primary templates retain their
  written type-constraints and requires-clause spans for satisfaction.
  A non-template function of a templated class, including a friend or a
  constructor, owns the span of its trailing requires-clause (WP-4529).
  Its instantiated satisfaction keys use the written function's region.
  A satisfaction check can still lack a region for an abbreviated member
  template (such as the `subrange` constructor at libstdc++ `ranges_util.h:298`),
  a nongeneric lambda, a deduction guide, or the implicit `operator==`
  generated by a constrained defaulted `operator<=>`.
  Off, nothing is recorded or allocated (`subst_mem() == (0, 0)`). Read APIs:
  `WrittenRefs::subst_region`
  (resolving member partials to their written pattern) and
  `WrittenRefs::subst_region_spans`. `WrittenRefs::truncate` drops regions,
  `outer_bound` records, and keys (including zero-row keys) whose region lost
  an entry.
- **Close accounting.** For a committed key `K`,
  `unaccounted(K) = region_unaccounted + misses + unlinked_delegations`,
  stored as a saturating `u16` (`0..=0xFFFE`) in `SubstKey`'s two padding
  bytes (keeping `size_of::<SubstKey>() == 24`), with `0xFFFF`
  (`SUBST_NO_ACCOUNT`, `unaccounted=?`) when no region table exists for the
  pattern (e.g. imported from a keys-off prefix or a module image whose span
  was non-contiguous). In a `Constraint` region, both `REF_DEPENDENT`
  and `REF_WOULD_BE_DEPENDENT` entries need an account (WP-4529).
  A definition-time binding for a would-be-dependent name, such as
  `ok` in `requires (ok)` on a member of the current instantiation, is
  unaccounted when the constraint has no qualifying row for it.
  A Satisfaction key also counts a miss for a resolved variable row
  when the variable was instantiated from a value-dependent
  initializer (WP-4618).
  For example, a row resolving `Trait<T>::value` records its binding
  while evaluating that variable's initializer can perform dependent
  lookup outside the key's region. The miss is charged whether or not
  the variable's initializer has been instantiated yet.
  A resolved enumerator follows
  the same rule, including an implicit value that counts up from an
  earlier dependent initializer. An inherited declaration contributes a
  miss when the naming class has a dependent base in its instantiation
  pattern. During constant evaluation, a call can contribute a miss when
  substituting its constexpr function's pattern body can need dependent
  lookup, or when the instantiated body has no pattern body to check.
  This also covers lambda call operators, constructor bodies, written
  mem-initializers, and default member initializers that an aggregate or
  constructor uses. The check uses the source initializer when substitution
  has removed its dependence. This includes evaluation of nested
  requirements and template arguments. The account counts one miss per
  affected lookup row or potentially evaluated call, construction, or
  default initializer expression (WP-4635). For a construction, the check
  follows both implicit and written initializer expressions, including
  member and base-class initialization. It checks the written initializers
  and body of each reached constexpr constructor for dependent lookup and
  follows its instantiated initializers for dependent default member
  initializers. The evaluated construction counts one miss even if several
  subobject initializations need dependent lookup (WP-4647).
  Transitive dependence through non-templated callee code, virtual
  dispatch, or a function pointer is outside this check (WP-4641).
  A committed PartialMatch or DefaultArg key also accounts for these
  dependent value uses. A key that binds a name supplied by an accepted
  partial with a miss records a miss of its own. It looks up the actual
  matched partial and the specialization's canonical arguments, including
  the partial substituted into an instantiated member template. The same
  check applies when the specialization was formed earlier. An unavailable
  match key contributes a miss. When a deduced default is accepted, its
  recorded bindings to these partials, other dependent value bindings,
  missed occurrences and evaluated calls can contribute a miss to the
  caller before the default's rows are rekeyed (WP-4636).
  Accepted-side evidence through a substituted function return type, an
  alias-template key or a typedef that depends on a partial's value is
  covered separately by WP-4649.
  These rules are the coverage of dependence that a definition-time
  binding hides: would-be-dependent spellings in constraint regions
  (WP-4529), reads of value-dependent variables through resolved
  dependent references (WP-4618), and the evaluation cases above
  (WP-4635). Other cases are known gaps.
  A potentially evaluated reference to a variable template specialization
  can delegate to the Satisfaction account of its direct dependent
  concept-id initializer (WP-4629). This also covers a definition-time
  binding with no dependent row, as in `K<T> = flag<T>` for
  `flag<T> = HasBar<T>`. The selected specialization provides the
  concrete initializer on cold and warm evaluations. A full mapping of
  plain type parameters or non-dependent types to non-pack type
  parameters links directly to the concept's key. The same link can run
  through a variable template id with a definition-time binding, or a
  qualified reference to a class template's own static data member. Each
  forwarding template-id needs a full plain type argument list and an
  unconstrained primary without partial specializations.
  A reference with a value-dependent initializer adds a miss when the
  account cannot link it this way. A primary initializer consisting of a
  pure builtin trait can be exempt when the variable template has no
  partial specializations and the operands name its bare type parameters
  and substitute to the key's own type arguments. The exempt traits are
  `__is_same`, `__is_void`, `__is_nullptr`,
  `__is_integral`, `__is_floating_point`, `__is_arithmetic`, `__is_array`,
  `__is_bounded_array`, `__is_unbounded_array`, `__is_pointer`,
  `__is_lvalue_reference`, `__is_rvalue_reference`, `__is_reference`,
  `__is_member_pointer`, `__is_member_function_pointer`,
  `__is_member_object_pointer`, `__is_enum`, `__is_union`, `__is_class`,
  `__is_function`, `__is_fundamental`, `__is_compound`, `__is_object`,
  `__is_scalar`, `__is_const`, `__is_volatile`, `__is_signed`, and
  `__is_unsigned`. WP-4654 tracks the missing account for selecting a
  constrained variable template partial specialization. A key whose
  evaluation depends only on that selection can report complete.
  - **Reach counting (multi-reach).** An entry reached once uses the per-entry
    qualifying-row rule (§18.14.2: `entity.is_some()` or
    `SPEC_BUILTIN | SUBST_DEPENDENT | REF_UNRESOLVED`); an entry reached more
    than once (multi-element pack
    expansions such as `typename Ts::X...`, or re-substitution) must have a
    qualifying row (or positive not-reached mark) for every reach, else it is
    recorded in `subst_reach_short(K)` and counted as unaccounted.
  - **Empty pack expansions and probe truncation.** `Substituter::sweep_empty`
    suspends with `SuspendKind::EmptySweep` (distinct from `SuspendKind::Trial`)
    so visited recording sites positively mark entries not-reached on the
    owning recording scope (`subst_not_reached(K)`). When a pack probe in
    `expand_pattern_impl` finds a pack (`found.is_some()`), the active
    recording scope's rows, events, delegations, pending overload sets, and
    misses are truncated back to their pre-probe state so empty expansions
    keep no probe rows and row sets do not depend on operand order.
  - **Key-scoped misses.** Concrete resolution misses while a recording key
    scope owns the lookup increment `scope.misses`. A completed key commits
    these misses by `SubstKeyId` (`subst_misses(K)`). They affect only that
    key's completeness account. The `spec_misses()` table records misses
    independently for ordinary row owners, including aliases and defaults
    with keys of their own (WP-4470).
  - **Explicit delegation records.** Sub-substitutions without a
    specialization identity (`alias_template_type`, `default_template_arg_in`,
    `check_concept` / `check_constraints`, and `partial_constraints_ok`) record
    explicit `SubstDelegation` records persisted on the key
    (`WrittenRefs::subst_delegations(K)`). A live recording scope keeps
    the first encounter of each identity. PCH and BMI preserve that record
    order. The order depends on the substitution's traversal, so readers
    use identities for the join. BMI import can remap distinct records to
    the same identity, so an identity can repeat in an imported key (WP-4482).
    `WrittenRefs::subst_delegation_key(d)` finds the committed
    target. A delegation with a committed target key is linked when that key
    has a numeric account. With no target key, a delegation is
    linked when its target's recorded region is provably trivial
    (`linked-trivial`, e.g. `void_t`, `type_identity_t`, `__void_t`,
    `concept = true`). A `Constraint` region containing a would-be-dependent
    entry cannot establish triviality. An unlinked delegation counts as
    unaccounted.
    A consumer certifying completeness must follow the delegation records
    recursively, requiring `unaccounted() == Some(0)` on every reached key.
    It can accept a missing target key only when
    `WrittenRefs::is_delegation_trivial` proves the target trivial. Use the
    key identity to avoid revisiting a key. A parent's numeric zero accounts
    for its own lookups and links, so a delegated key can still have missing
    rows (WP-4476). The satisfaction cache replays a cached answer to
    establish a missing non-trivial key. An existing key keeps its account
    when the cache reuses the answer.
    Non-trivial alias substitutions commit their own key (§18.14.1), which also
    satisfies any parent delegation.
    A non-trivial dependent default can commit a `SubstKind::DefaultArg`
    key after successful substitution and argument checking
    (§18.14.1, §18.14.3).
    An active parent key records its delegation to that default.
    Inherited defaults and instantiated member-template defaults account
    for the original parameter that wrote the default.
  - **Explicit outer-bound records for member partials.** When an enclosing
    class specialization creates member partial `M`, live qualifying `specs()`
    rows for entries in the written partial's region are captured as explicit
    `OuterBoundEntry { entry, spec }` records naming the enclosing class
    specialization (`WrittenRefs::subst_outer_bound(K)`), so the join to
    `specs()` is by `DeclId`.
- **Carriage, verifier, and census.** PCH `FORMAT_VERSION` 241 and BMI
  `IMAGE_VERSION` 134 carry the account count, region spans (BMI validates
  contiguity on merge and drops non-contiguous regions to `?`), `outer_bound`
  records, delegation records, and sparse per-key metadata. Under
  `KILN_VERIFY_WRITTEN_REFS=1` (and `-fkiln-dump-written-refs`), the
  differential verifier independently recomputes committed key accounts from
  committed tables and checks invariants 1–3. The ordinary-miss part of
  check 3 applies when all committed `PartialMatch` keys for a written
  partial have `unaccounted=0` and the table has no prefix or module gap.
  It requires the absence of a match miss naming that written partial
  at its template-id anchor. A shared source range does not identify
  the lookup owner. An alias, default argument or other ordinary lookup
  may record a miss there under its own owner, and a carried key gap
  can leave a miss for an omitted match. The hidden driver flag
  `-fkiln-dump-written-ref-census` and `cargo xtask written-refs census`
  aggregate completeness counts by kind, role, and reason. The census
  also totals ordinary occurrence misses separately from key accounts.
  The normal written-reference dump names unaccounted region entries by location,
  role, and spelling, and unlinked delegations by target key (WP-4465).
  A count with no recorded occurrence is shown as misses or other.
  The census also counts short-circuited dependent lookups whose written
  ranges are inside skipped atoms. This diagnostic count leaves the
  completeness account unchanged. In libstdc++, for example, callers of
  `__unicode::operator==` link to four keys whose accounts include the
  skipped `!=` in the right-hand requirement (WP-4529).
  The census compares counts against tracked
  baselines in `tests/written_refs_census/` (after WP-4255 and WP-4256,
  `tests/written_refs_census/conformance-written-refs.txt` records
  `files=246`, `kind=partial keys=93 complete=85 no-account=0`,
  `unaccounted by role: expr 1  nns 1  type 1` with `designator` at `0`,
  `unaccounted by reason: silent 3  miss 2  delegation:alias 2  delegation:sat 2  delegation:default 1  ttp-head 0  nttp-type 0  reach-short 0`,
  `not-reached by reason: empty-expansion 7`, `foreign: 0  expanded: 0`).

A limit: an `Args` slot holds an expression argument as substituted,
before the conversion to the primary template's parameter type that the
comparison with the specialization's arguments may run
([temp.arg.nontype]/1); the converted value is the key's `args`.

Roots are recorded exactly when keys are: one switch. The match builds
a root only for a scope that records (`key_scope_records`); the scope
keeps its slots (`key_scope_set_root`, pooled like the row buffer) and
the close commits them with the rows. A run that records and then
withholds its key is counted per kind, `subst_not_completed(kind)`, and
in the memory row
`written_refs.subst.not_completed` (count: the sum; no bytes). It counts
runs, not identities; it is this parse's own and is not carried. A match
rejected before any substitution (the shape prefilter or deduction) is
not counted. Completed dependent defaults withheld by §18.14.3 instead
increment `subst_withheld_defaults()` and the memory report's
`written_refs.subst.withheld_defaults` count. That count is parse-local.

#### 18.14.12 Attempt records (WP-4670)

The table represents discarded substitutions with outcome `Failed` or
`Rejected`. Partial specialization matching, alias template substitution,
class/variable/alias default template argument substitution, and function
template deduction commit a `Failed` key (or, for deduction, a `Rejected`
key) when the substitution has concrete arguments and reached at least one
lookup, delegation or miss before failing in SFINAE or being rejected. An
unsupported lookup that poisons its scope, a newly created closure in the
attempt, a diagnosed error, the instantiation depth limit, a canonical-root
replay failure on a semantically completed alias, dependent arguments, a
`SubstFail::child` index at or above `SubstFail::NO_CHILD`, or reaching the
per-translation-unit attempt-key table limit (`ATTEMPT_KEY_LIMIT`,
`1 << 20`, counted parse-locally in `written_refs.subst.attempt_limit`)
prevent committing an attempt key. A `Failed` key carries its reached rows
and, for a failed name lookup, an unresolved row. Its `naming_class`
identifies the class searched for a qualified or member name. An
unqualified call can carry its ADL set. The `found` field can identify a
declaration lookup reached but could not use.

`WrittenRefs::subst_fail` returns a failure point on each `Failed` key.
`SubstFail` holds the failing dependent entry when available, the index of
a failed child in the key's delegations or `NO_CHILD`, and a `FailReason`.
The reason is a diagnostic identifier or one of `Mismatch`, `Constraint`,
`Child` and `Memo`. When a child `Alias` or `DefaultArg` fails directly
under a recording attempt scope (outside a `requires`-expression
requirement) with a committed or matched `Failed` key, the parent records
`FailReason::CHILD` and links `child` to that delegation. Rejection of a
deduced template template argument uses `Mismatch` across compatibility
modes. A failed partial match can use a `Failed` root slot and `NotReached`
slots for the remainder; failed `Alias`, `DefaultArg`, and `Deduction` keys
carry an empty root. `subst_after_failure` gives the suffix of
`subst_not_reached` skipped after the failure. A failed attempt accounts
the reached prefix of its region (or, for `Deduction`, its reached
occurrences and delegations). Uncovered reached occurrences, unlinked
delegations and pending lookups still count against the key. An attempt
discarded before reaching any evidence needs no key. A repeat of the same
`PartialMatch`, `Alias`, `DefaultArg`, or `Deduction` identity compares its
outcome class and failure point (`entry`, `reason`, and child delegation
target; `Skip` repeats track their first failed lookup entry and child
delegation, and `Deduction` repeats also compare buffered rows and
delegations). Any disagreement marks the committed key as diverged. When a
replayed written-lookup memo carries a miss covered by the committed
`Failed` `Alias` key matching the exact `(template, canonical args)`
identity, the replay records a delegation to that failed key in place of
the miss; absent or non-matching identities retain the ordinary miss.

A `Deduction` key uses the function template's first declaration and the
canonical arguments known at the step that ended the attempt. Its scope
opens lazily on the first SFINAE frame of `deduce_spec` when the template
is a written `FunctionTemplate` (synthesized implicit deduction guides,
partial ordering, resolution trials, and image builds open no `Deduction`
key), stays open across the deduction's frames including the function
template's own default template-argument frames, and commits nothing when
a specialization forms (`Succeeded`). Its `extra` is
`step << 24 | explicit_count << 16 | index`. The steps are `Explicit` (1),
`Deduce` (2), `Default` (3), `Signature` (4) and `Post` (5). `Explicit` and
`Default` use a zero-based parameter index; `DeductionExtra::try_new`
returns `None` when an indexed step's parameter index overflows `u16`, and
either overflow or an index at or above the template's parameter count
withholds the key (`not_completed`). The other steps use index zero. The
count of explicitly supplied arguments saturates at 255. A `Deduction` key
has an empty root, zero foreign rows, and a numeric completeness account
(`reach_short + misses + unlinked_delegations + diverged`). A `Failed`
`Deduction` key records its failure point (including `FailReason::CONSTRAINT`
with a `Satisfaction` delegation when associated constraints fail after
earlier evidence, `FailReason::CHILD` when a child attempt key failed, and
`FailReason::MEMO` for a memoized failure). Replaying a memoized signature
failure from `fn_spec_failures`, or a cached specialization rejected at
`Post` without re-substituting its signature or `explicit`-specifier,
delegates to the already committed matching `Deduction` key without
marking divergence. A `Rejected` key records the substituted evidence up
to rejection (arity, deduction mismatch, conversion, or incomplete
deduction) with no failure point. Call resolution decides whether a
candidate is viable.

A caller delegation uses the target identity. `subst_delegation_key`
resolves it to a committed key, and an unlinked edge remains incomplete.
`subst_diverged` denotes conflicting evidence for an identity and adds
one to a numeric account when first set. A comparison covers the whole
key record, including outcome. Sound comparison requires keys of every
outcome together with the specialization rows in `specs()`. Downstream
tools fail closed if a record diverged or if a failed attempt's account
is not exactly zero.

Snapshots and native images carry these fields with the rest of the
key. Restores validate the outcome and kind, the presence of a failure
point on exactly the failed keys, its dependent entry and child bounds,
the after-failure suffix, and the deduction step and parameter index.
A native image that cannot carry a failure point leaves its whole key
out and counts it. A carried caller retains its edge to an omitted
attempt. If a previously accounted target is lost during image import
or rollback, the caller charges one for that edge. An image that carries
a diagnostic failure reason validates the ordered diagnostic table
before interpreting its identifier.

Attempt records add `failed` or `rejected` to the row and key summary.
The summary shows `diverged` when set. An unresolved row prints its
`naming` when available. A failed key prints
`keys  key=<header> fail=<reason>[ at=<position>][ child=<header>]`.
Other lines use `not-reached=after-failure at=<position>` for the suffix
and `delegation=<header>` for a linked edge to or from a committed attempt.
A deduction header uses the function template's semantic signature,
template head and constraints, followed by the key arguments and
`#<step>[<index>]/e<count>`.

### 18.15 Token-less selections (WP-3706)

The main written-reference table (§18.2–§18.13) is keyed by written
tokens. Several C++ constructs cause semantic lookups and function
selections that have no written name or operator token of their own:
range-for iterator operations, structured-binding protocol lookups,
implicit conversions, `new`/`delete` allocation/deallocation and
destructor calls, coroutine awaiter and promise calls, and the subobject
comparisons inside defaulted comparison bodies. A refactoring client
renaming or moving `n::begin`, `n::get`, `n::S::operator bool`, a
converting constructor, `n::T::operator new`, `await_transform`, or a
member comparison reached by `operator== = default` must see every site
that selects it.

The token-less selections table records these selections alongside the
main table under the same opt-in switch (`FrontEndOptions::written_refs`
/ `-fkiln-written-refs` / `-fkiln-dump-written-refs`). With recording
off, nothing is allocated and every recording site pays one branch on
`records_written_refs()`.

#### 18.15.1 Contract and row shape

`Ast::token_less_selections()` (and `WrittenRefs::token_less_selections()`)
yields the live rows (`TokenLessSelection`, 48 bytes, a `size_of` unit
test) in recording order:

| field | type | meaning |
|---|---|---|
| `cause` | `TokenLessCause` (8) | the AST node that caused the selection: `Expr(ExprId)`, `Stmt(StmtId)`, `Decl(DeclId)`, or `None` when imported from a module image whose non-inline function body was not carried |
| `loc` | `Loc` (4) | source location of the causing construct (used for deterministic dump ordering and module-image entries whose body is not carried) |
| `holder` | `Option<DeclId>` (4) | the declaration whose definition holds the implicit use (WP-3957; "Holders" below) |
| `spec` | `Option<DeclId>` (4) | the specialization whose instantiation made this selection (§18.9.2), or `None` for non-dependent code (including non-dependent selections inside a template definition) |
| `entity` | `Option<DeclId>` (4) | the selected declaration (a specialization where one is selected, canonical first declaration as §18.2), or `None` when a built-in operation was selected |
| `found` | `Option<DeclId>` (4) | what lookup found when it differs from `entity` (the template of a specialization, or a using-shadow) |
| `udir` | `Option<DeclId>` (4) | the using-directive ordinary lookup found `entity` (or `found`) through (§18.7.3) |
| `adl` | `Option<AdlSetId>` (4) | the associated ADL set (§18.7.4), interned in the main table's `adl_sets` via `Sema::adl_associated_set` / `Sema::adl_lookup_explained` |
| `index` | `u32` (4) | 0-based ordinal for repeated roles (`I` of `TupleElement` and `Get`; subobject ordinal of `DefaultedCmpMember`), else 0 |
| `role` | `TokenLessRole` (1) | which compiler-initiated selection this row records (§18.15.2) |
| `how` | `RefLookup` (1) | how lookup found `entity`: `Member`, `Qualified`, `Unqualified`, `Adl`, `Both`, `Builtin`, or `None` |
| `flags` | `u8` (1) | `REF_REWRITTEN` and `REF_REVERSED` for rewritten/reversed comparisons (`RangeNe`, `DefaultedCmpMember`); `TOKEN_LESS_DEAD` (`0x80`) for rows dropped by SFINAE rollback (never exposed through the read API) |

**Holders** (WP-3957). A tooling client reads a row as "this use, held
by `holder`, reached `entity` through `routes`", so `holder` follows the
rule of an entry's `enclosing` (§18.3), as if a name were written where
the selection happens:

- `DefaultedCmpMember`: the defaulted comparison function itself, the
  particular declaration defaulted (an out-of-class `= default` is held by
  that definition; the implicit `==` of a defaulted `<=>` by that `==`).
  `cause` stays its first declaration.
- `TupleSize`, `TupleElement`, `Get`: the decomposition declaration (it
  holds its initializer's names, [dcl.struct.bind]/1), at namespace or
  block scope alike.
- A coroutine's implicit initial and final suspend points
  (`promise-initial-suspend`, `promise-final-suspend` and the
  `operator-co-await`, await-hook and conversion rows of those two
  awaits): the coroutine. They are built at its first `co_await` or
  `co_yield`, which may be inside a variable's initializer; their rows
  are pinned (`WrittenRefs::pin_token_less_since`) and no claim moves
  them. In a specialization they are built with no initializer claimant
  (`Sema::written_tl_claimant` is cleared around them), so they are held
  by the coroutine's pattern (`in=ct spec=ct<int>`).
- Every other role: the context a name written at the causing construct
  gets when recorded (`Sema::ctx`, a requires-expression's parameter scope
  giving way to the context around it): the function, lambda call
  operator, class or namespace whose body holds it. A declaration that
  claims the names parsed since its mark (§18.3: a variable with its
  initializer, a field with its default member initializer, an
  enumerator, a `static_assert`, a templated declaration with its
  template-head) claims the non-dependent rows (`spec: None`) recorded
  since the same mark by the same test (`WrittenRefs::claim`; a claim that
  makes a row a duplicate of a live one drops it), so a conversion in a
  variable's initializer is held by the variable, as the initializer's
  names are.
- A per-specialization row (`spec: Some`) is held by the pattern's
  holder, as a per-specialization expression row is held by its pattern
  entry's `enclosing` (§18.12): `spec=` names the specialization, `in=`
  the pattern declaration that holds the construct (`Box::sum`, not
  `Box<int>::sum`, for a range-for in a member function of `Box<int>`;
  the pattern's `operator==` for a defaulted comparison of a class
  template specialization). It is the declaration of the definition as
  written that the holder in the instantiation, or the nearest
  declaration around it inside the specialization, was substituted from,
  through every enclosing instantiation: a member or the specialization
  (`Ast::instantiated_from`), a block-scope variable or decomposition, a
  closure or its call operator (`Sema::written_tl_patterns`, recorded as
  the substitution makes them). A row recorded while a variable's
  initializer is substituted, in the context around that variable, is
  held by the variable, as the pattern's claim gives its initializer's
  names (`in=Box::@109:10` for a dependent structured binding,
  `in=f(type-parameter-0-0 &)::(lambda)::operator()` for a range-for in a
  lambda of `f`).
  Where the construct lies outside the specialization (a default
  template argument substituted while deducing at the call) the
  templated declaration holds it, as it holds its template-head's names
  (§18.3); so does a specialization whose definition is not
  instantiated (its template's pattern). Claims never touch these rows.

`holder` is `None` only where an entry's `enclosing` is too: a row
imported from a module image whose holder is a declaration of a
non-inline function body the image does not carry (§18.15.5), and rows
built by hand through the API. Every row the compiler records itself has
one.

Exact duplicate rows are kept once. `WrittenRefs::truncate` truncates
`token_less` back to a `RefMark` if a caller rewinds a mark (the
parser's tentative disambiguator is token-only and creates no AST or
Sema nodes). Discarded speculative Sema captures (`Sema::capturing`
trials whose AST nodes are thrown away — e.g. `static_cast`-to-array
`perform_init`, coroutine promise-constructor trials and failed
`build_suspend`, failed `build_for_range` / `has_begin_end` /
`rebuild_with_dereference`, `verify_paren_aggregate_init`, `enable_if`
conversion probes, `two_phase_call` / `two_phase_operator`, and
expansion-statement fallback probes) roll back the token-less rows
recorded at the caller's specialization level since the capture began
(`Sema::rollback_token_less` -> `WrittenRefs::drop_token_less_matching`),
while preserving rows from any nested template instantiation that
succeeded and was cached. SFINAE deduction failure drops rows recorded
for the failed template or specialization just like `SpecRef` (§18.9.3).

#### 18.15.2 Roles and causes

Each role's `cause` is the single AST node that owns the implicit
selection so a client holding an expression, statement, or declaration
can query `Ast::token_less_for(cause)` directly:

| role (dump spelling) | `cause` | why that node | `entity` / `how` / `index` |
|---|---|---|---|
| `RangeBegin` (`range-begin`), `RangeEnd` (`range-end`) | `Stmt(CXXForRangeStmt)` | the range-for statement owns its `__begin`/`__end` initialization | member `v.begin()`/`v.end()` (`Member`), ADL `begin(v)`/`end(v)` (`Adl` + ADL set, [stmt.ranged]/1.3.3), or built-in array (`None`, `Builtin`) |
| `RangeNe` (`range-ne`), `RangeInc` (`range-inc`), `RangeDeref` (`range-deref`) | `Stmt(CXXForRangeStmt)` | the range-for statement synthesizes `__begin != __end`, `++__begin`, `*__begin` | recorded when operator overload resolution runs on a class/enum iterator: selected operator (`Member`/`Adl`/`Both`/`Unqualified`, `udir`, ADL set, `REWRITTEN`/`REVERSED`) or built-in (`None`, `Builtin`, ADL set) |
| `TupleSize` (`tuple-size`) | `Decl(Var)` (`DecompositionDecl`) | the decomposition declaration triggers [dcl.struct.bind]/4 protocol lookup | `std::tuple_size<E>` specialization (`found` = `std::tuple_size` template, `Qualified`) |
| `TupleElement` (`tuple-element`) | `Decl(Var)` (`DecompositionDecl`) | one per binding index `I` in tuple-like decomposition | `std::tuple_element<I, E>` specialization (`found` = `std::tuple_element` template, `Qualified`), `index = I` |
| `Get` (`get`) | `Decl(Var)` (`DecompositionDecl`) | one per binding index `I` | member `e.get<I>()` (`Member`), ADL `get<I>(e)` (`Adl` + ADL set, `found` = template/shadow), or built-in (`None`, `Builtin`) for array, vector, complex, or aggregate member decomposition; `index = I` |
| `ConvertingCtor` (`converting-ctor`) | `Expr(ImplicitCastExpr)` (`ConstructorConversion`) or `Expr(CXXConstructExpr)` (reference binding / copy-list) | the implicit conversion expression itself is the point of conversion | selected `CXXConstructor` (`found` = ctor template or using-shadow, `Member`) |
| `ConversionFunction` (`conversion-function`) | `Expr(ImplicitCastExpr)` (`UserDefinedConversion`) | the `UserDefinedConversion` cast wraps the implicit `operator T()` call | selected `CXXConversion` (`found` = template or using-shadow, `Member`) |
| `BuiltinConversion` (`builtin-conversion`) | `Expr(ImplicitCastExpr)` | the `ImplicitCastExpr` performs the built-in standard conversion | `None`, `Builtin` for value/type-converting standard conversions (`IntegralCast`, `IntegralToFloating`, `IntegralToBoolean`, `PointerToBoolean`, `DerivedToBase`, `NullToPointer`, etc.; excludes `LValueToRValue`, `NoOp`, array/function decays, `ToVoid`, and compiler-internal casts synthesized directly inside implicit special-member / defaulted-comparison / inheriting-constructor bodies) |
| `OperatorNew` (`operator-new`) | `Expr(CXXNewExpr)` or `Stmt(CoroutineBodyStmt)` | the `new`-expression or coroutine body owns the allocation lookup | selected `operator new`/`operator new[]` (`found` = template/shadow); `Member` for class/promise-scope, `Qualified` for global |
| `OperatorDelete` (`operator-delete`) | `Expr(CXXDeleteExpr)`, `Expr(CXXNewExpr)` (usual or placement deallocation for constructor-exception cleanup, [expr.new]/25), or `Stmt(CoroutineBodyStmt)` | the `delete`-expression, `new`-expression cleanup, or coroutine body owns the deallocation lookup | selected `operator delete`/`operator delete[]` (`found` = template/shadow); `Member` for class/promise-scope, `Qualified` for global |
| `Destructor` (`destructor`) | `Expr(CXXDeleteExpr)` | the `delete`-expression invokes the element destructor ([expr.delete]/6) | selected `CXXDestructor` (`Member`) for class element types (unless skipped by non-virtual destroying delete), or `None` (`Builtin`) for non-class element types |
| `AwaitTransform` (`await-transform`) | `Expr(CoawaitExpr)` | the await-expression invokes `promise.await_transform(e)` ([expr.await]/3.2) | selected `await_transform` (`found` = template/shadow, `Member`) |
| `OperatorCoAwait` (`operator-co-await`) | `Expr(CoawaitExpr)` or `Expr(CoyieldExpr)` | the await/yield expression (including `initial_suspend`/`final_suspend` implicit awaits) invokes `operator co_await` ([expr.await]/3.3) | selected `operator co_await` (`Member`/`Adl`/`Both`/`Unqualified`, `udir`, ADL set) or `None` (`Builtin`) when the awaitable is its own awaiter |
| `AwaitReady` (`await-ready`), `AwaitSuspend` (`await-suspend`), `AwaitResume` (`await-resume`) | `Expr(CoawaitExpr)` or `Expr(CoyieldExpr)` | the await/yield expression invokes the three awaiter hooks ([expr.await]/3.6–3.8) | selected member function (`found` = template/shadow, `Member`) |
| `PromiseYieldValue` (`promise-yield-value`) | `Expr(CoyieldExpr)` | the `co_yield` expression invokes `promise.yield_value(e)` ([expr.yield]/1) | selected `yield_value` (`Member`) |
| `PromiseReturnValue` (`promise-return-value`), `PromiseReturnVoid` (`promise-return-void`) | `Stmt(CoreturnStmt)` or `Stmt(CoroutineBodyStmt)` (implicit fallthrough) | the `co_return` statement (or coroutine body on fallthrough) invokes the promise return hook ([stmt.return.coroutine]) | selected `return_value` / `return_void` (`Member`) |
| `PromiseGetReturnObject` (`promise-get-return-object`), `PromiseInitialSuspend` (`promise-initial-suspend`), `PromiseFinalSuspend` (`promise-final-suspend`), `PromiseUnhandledException` (`promise-unhandled-exception`), `PromiseGetReturnObjectOnAllocFailure` (`promise-get-return-object-on-alloc-failure`) | `Stmt(CoroutineBodyStmt)` | the coroutine body owns the promise lifecycle calls ([dcl.fct.def.coroutine]/5) | selected promise member (`Member`) |
| `DefaultedCmpMember` (`defaulted-cmp-member`) | `Decl(Function)` (`= default` comparison operator) | the defaulted comparison declaration owns its implicit body ([class.compare.default]) | one row per subobject comparison (direct bases then non-static data members, flattening anonymous structs, or the complete object for secondary `!=`/`<`/etc.; two rows when `<=>` synthesizes `==` and `<`): selected operator (`Member`/`Adl`/`Both`/`Unqualified`, `udir`, ADL set, `REWRITTEN`/`REVERSED`) or built-in (`None`, `Builtin`, plus ADL set for class/enum); `index` = 0-based subobject ordinal |

No other implicit call has a row: a copy or move constructor that
initializes an object from one of its own class (or a derived one; a
written expression or declaration names the class there), a destructor
run at the end of a scope or full-expression, a temporary's or
member's, and an implicitly declared or defaulted copy or move
assignment operator's member-wise calls. These have no lookup a
refactoring client could redirect apart from the class itself, which
the written type names (WP-3957 states the boundary; nothing is
recorded for them).

#### 18.15.3 Templates

Following §18.9:

- A selection that does **not** depend on a template parameter (even
  inside a template definition) is resolved once at definition time and
  recorded once with `spec: None`. Instantiations of the template do not
  record duplicate rows for it (deduplicated by `(spec, loc, role,
  index, entity)` against both the top-level pattern `spec: None` and
  any enclosing specialization owning a nested template such as a
  generic lambda's `operator()`).
- A selection that **does** depend on a template parameter is resolved
  per specialization and recorded with `spec: Some(spec)` where `spec`
  is `Sema::written_spec_key()` (§18.9.2). No pattern-level row is
  emitted for it beyond what §18.9 already records for dependent written
  tokens. Coroutine function templates defer coroutine-traits, promise,
  and awaiter protocol resolution until instantiation (even when the
  return type is non-dependent), so all coroutine hooks — promise calls,
  implicit `initial_suspend`/`final_suspend` awaits, and explicit
  `co_await`/`co_yield`/`co_return` — are recorded consistently per
  specialization.
- Compiler-synthesized implicit special-member bodies (`SynthKind::Special`
  / `Comparison` / `Inheriting` at the synthesis depth) suppress
  internal token-less rows (such as `UncheckedDerivedToBase` or
  `BitCast` for `__builtin_memcpy`) so lazy synthesis inside an
  unrelated template instantiation never attributes rows to the caller's
  specialization; deeper template instantiations triggered from them
  (such as default member initializers) still record normally, and
  defaulted comparisons record their `DefaultedCmpMember` rows
  explicitly.

#### 18.15.4 Read API and dump

Read API on `Ast` (forwarding to `WrittenRefs`):

- `Ast::token_less_selections() -> impl Iterator<Item = &TokenLessSelection>`
- `Ast::token_less_for(cause: TokenLessCause) -> impl Iterator<Item = &TokenLessSelection>`
- `Ast::token_less_naming(decl: DeclId) -> impl Iterator<Item = &TokenLessSelection>`
- `Ast::token_less_adl_set(row: &TokenLessSelection) -> Option<&AdlSet>`

Dump (`-fkiln-dump-written-refs`): when at least one live row exists,
`WrittenRefs::dump` appends a sorted `token-less` section after the
main entries and `keys` block, one line per row:

```
token-less  <pos>  <role>[<index>] -> <entity> [found=<found>] [in=<holder>] [spec=<spec>] [rewritten] [reversed] how=<how> [udir=<ns>@<line>:<col>] [adl-ns=... adl-cls=... adl-enum=...]
```

`in=` prints the holder as an entry's does (§18.6: `(tu)` for the
translation unit; a pattern without template arguments).

`[<index>]` is printed for indexed roles (`tuple-element`, `get`,
`defaulted-cmp-member`). Lines are sorted by `(pos, role, index, spec,
entity)` so instantiation order does not affect the dump.

#### 18.15.5 Carriage and cost

- **PCH snapshots.** `WrittenRefsSection::token_less` carries the live
  rows (`FORMAT_VERSION` 203; with `holder` and the instantiation map `Sema::written_tl_patterns` that pattern holders are found through since 228, WP-3957), validated
  on restore (every `adl` id in range; live rows indexed in
  `token_less_seen`).
- **Module images.** The `refs` section (spec/modules.md §11.11)
  carries `token_less` (`IMAGE_VERSION` 112): `cause` maps through
  `expr_word`, `stmt_word`, or `ref_word` when the node belongs to a
  carried body/declaration, or `TokenLessCause::None` when from a
  non-inline function body omitted by the image (preserving `loc` so the
  dump matches a replay identically). `holder` is a tenth word
  (`IMAGE_VERSION` 124, WP-3957), `NONE` when the image does not carry the
  holder's declaration (the importer's row then has `holder: None`).
  Entries in the preamble are skipped (the importer records them by
  replaying the preamble).
- **Cost.** Measured on `#include <bits/stdc++.h>` (`-fsyntax-only
  -std=c++2c`, release build):
  - Off: zero allocations and one predictable branch at each recording
    site; live heap is identical to baseline (`43,854,045` B live,
    `65,150,011` B reserved; peak RSS `93,032` KB vs `93,072` KB
    baseline).
  - On (`-fkiln-dump-written-refs`): `12,862` token-less rows recorded,
    adding `2,013,968` B live heap (`written_refs` `11,007,940` ->
    `13,021,908` B; total live `54,861,985` -> `56,875,953` B, +3.7%)
    and `+4,500` KB peak RSS (`200,676` -> `205,176` KB, +2.2%).

Tests: `crates/kiln_ast/src/written_refs.rs`
(`token_less_selection_size_and_ops`), `written_refs_carry.rs`
(`token_less_round_trip_and_validation`),
`crates/kiln_sema/src/bmi_image/refs.rs`
(`token_less_round_trip_and_validation`),
`crates/kiln_parse/tests/written_refs.rs`
(`token_less_selections_through_the_api`,
`token_less_off_records_nothing`, `token_less_holders_and_claims`),
`crates/kiln_driver/tests/written_refs_carry.rs`
(`token_less_pch_and_module_round_trip`), and
`tests/conformance/written_refs/token-less-*.cpp`
(`token-less-range-for`, `token-less-struct-bind`,
`token-less-conversions`, `token-less-new-delete`,
`token-less-coroutines`, `token-less-defaulted-cmp`; holders and
defaulted-comparison routes, WP-3957: `token-less-holders`,
`token-less-cmp-routes`, `token-less-cmp-using-decl-enum`, and the PCH
pair `token-less-pch` / `token-less-pch-include`).

### 18.16 Lookup routes (WP-3885, WP-4142)

Requested by a tooling client that moves `using detail::operator|;` or
other namespace-scope declarations across namespaces: knowing only the
associated namespaces (`AdlSet::namespaces`) and the resolved entity does
not tell which associated entity brought each namespace, which lookup
names were considered, or every lookup route (including `UsingShadow`s
even on function template specializations) through which the selected
function was found.

#### 18.16.1 Scope and zero-cost opt-in

Everything in this section is recorded **only** when written references
are on (`Sema::records_written_refs()`). When written references are off,
bringer tracking in `AssocSet` is disabled (`track_bringers == false`),
no route sets are computed or interned, and the tracked heap memory is
byte-identical to a build without this feature.

Scope: every `WrittenRef`, `SpecRef`, `SubstRef`, and existing
`TokenLessSelection` row whose lookup is:

- an unqualified call (including direct non-overloaded calls such as
  block-scope functions, parenthesized `(f)(x)`, and implicit-`this`
  member calls);
- an unqualified non-call expression selecting a non-member function,
  such as `&f` or a function-to-pointer conversion;
- an unqualified namespace or namespace-alias name at the head of a
  nested-name-specifier or as the target of a using-directive or
  namespace-alias definition (WP-4163);
- a resolved, unqualified non-function written name found through a
  using-directive, including functional-cast types, type-valued qualifier
  components, and unscoped enumerators (WP-4536);
- a namespace-qualified name, including intermediate qualifier components
  and the terminal name, also when a splice names the namespace
  ([namespace.qual]/2, WP-4142);
- a class member name qualified by a type-valued specifier such as
  `decltype(e)::`, a type splice, or a pack-index-specifier (WP-4537);
- an operator (`[over.match.oper]`);
- a literal operator (`RefRole::UdSuffix`);
- an existing token-less unqualified/ADL/operator lookup (`RangeBegin`,
  `RangeEnd`, `RangeNe`, `RangeInc`, `RangeDeref`, `Get`,
  `OperatorCoAwait`, `DefaultedCmpMember`).

Ordinary lookup provenance comes directly from the original lookup.
ADL routes re-scan the associated namespaces for the selected winner.
Qualified expression lookup carries its raw candidates and path
evidence from the original walk. Other written name recording sites
verify provenance in the lookup context when recording the row.
`WrittenRefs` interns the resulting route sets.

For a non-call name, ordinary lookup supplies the candidates and
`[over.over]` can select a function using the target type. The selected
function receives the same ordinary routes as a call selecting that
function, including using-shadows and each proven using-directive path.
Non-call names do not perform argument-dependent lookup. Overload sets
preserve ordinary routes by candidate at the point of lookup. A function
template specialization uses its primary template's lookup key. When
definition-time routes are unavailable, the set is incomplete. This
includes template-ids resolved before the written name was recorded,
such as `&f<int>` when the parser resolves it directly, and template-ids
retargeted to a different template without route evidence.

**Presence (WP-3959, WP-4142, WP-4163, WP-4290, WP-4536).** Every namespace-qualified
component whose lookup found a declaration has a route set, including a
component in an overload set or an ambiguous lookup. Every unqualified
namespace or namespace-alias lookup in scope has a route set. Every
unqualified expression reference to a namespace-scope anonymous-union member
(including nested anonymous structs/unions inside one) has a route set.
A resolved unqualified non-function written name reached through a directive
gets its route set from the verified walk used for the first directive path.
Each route names the raw visible declaration and all steps along that path.
If an ambiguous lookup recovered with one declaration, its route set is
incomplete.
The other in-scope rows have a route set once their lookup selected a function
or recorded a failure. Other rows have no set. `route_state(id) -> RouteState`
(with `spec_route_state`, `subst_route_state`, `token_less_route_state`
and the `Ast::token_less_route_state` forwarder) answers

- `NotInScope`: no route set for a lookup outside the scope above,
  such as a name qualified by an ordinary class name or a non-call
  member access;
- `Complete`: the set carries `ROUTES_COMPLETE` (C5); its routes are all
  of them (empty for an unqualified member or built-in winner, or
  for a qualified lookup that found no declaration, C1);
- `Incomplete`: the set is present but fail-closed (C5); a client treats
  its routes as unknown and refuses.

`route_set_id`/`routes_complete` stay as they were (`routes_complete` is
`route_state == Complete`). The check is part of the invariant test
(§18.16.5, **P**): every unqualified function name, operator, or literal
operator row that selects a non-member function has a route set.
Allocation and deallocation lookups in `[expr.new]` and `[expr.delete]`
are outside this invariant. A leading `::` on those keywords is part of
the allocation or deallocation expression. An explicit operator name
such as `::operator new` is a namespace-qualified name. The
per-specialization row of a dependent
call keeps its route set (and `how`, and its ADL set) when building the call
instantiates a constexpr winner's definition whose own overload
resolutions run before the call's lookup is described (§18.9.4; the
resolution's rows are kept per overload set, not in a single
last-resolution slot).

#### 18.16.2 Bringers (A1–A2)

`AdlSet` carries, for each namespace in `adl_set.namespaces()`, the
associated entities that brought it (`AdlSet::namespace_bringers(ns_idx)`,
`AdlSet::namespaces_with_bringers()`). Templates of template template
arguments count as associated entities (`[basic.lookup.argdep]/3.2`).

- **A1:** every namespace in `adl_set.namespaces()` has at least one
  bringer.
- **A2 (`[basic.lookup.argdep]/3`):** entity `b` brings namespace `N` iff
  one of the following holds:
  - `N` is `E`, the innermost enclosing namespace of `b`;
  - `N` is reached from `E` by repeatedly adding the enclosing namespace
    of an inline namespace;
  - `N` is reached by repeatedly adding the inline namespaces directly
    contained in a namespace already in the set.

#### 18.16.3 Looked-up names (B)

`lookup_names(row) -> &[DeclName]` lists the written name first, followed
by each rewritten name whose candidates were considered
(`[over.match.oper]/3.4` in C++20+: e.g., `!=` -> `[operator!=,
operator==]`; `<`/`<=`/`>`/`>=` -> `[operator<, operator<=>]`; `==` ->
`[operator==]`).

#### 18.16.4 Route records (C1–C6)

`routes(row) -> &[Route]` where `Route { found: DeclId, kind: RouteKind }`
and `RouteKind` is:

- `Ordinary { scope: DeclId, udir: Option<UdirPath>, path: QualPath }`, where `udir` is
  the path of using-directives that made `found` visible, if any, and
  `scope` is the namespace, translation unit, or function owning the block
  scope in which `found` appears to ordinary lookup (see "Directive
  paths" below);
- `AdlNamespace { ns: DeclId }`;
- `AdlFriend { class: DeclId }`;
- `Qualified { ns: DeclId, path: QualPath }` for namespace lookup
  under [namespace.qual]/2;
- `Member { class: DeclId }` for class member lookup through a
  type-valued specifier ([class.member.lookup], WP-4537).

**Namespace steps (WP-4142, WP-4290).** `WrittenRefs::qual_steps(&Route)` and
`Ast::qual_steps(&Route)` resolve the route's interned `QualPath` as an
ordered slice of `QualStep`. `Udir(d)` follows a using-directive.
`Ast::using_directive_scopes(d)` returns its inhabiting scope and
nominated namespace, with namespace reopenings represented by their
primary contexts. `Inline(n)` enters the inline namespace `n` from
its enclosing namespace. `AnonRecord(r)` enters the anonymous union
or nested anonymous struct/union `r` from its enclosing scope
([class.union.anon]/1, WP-4290). The steps interleave in lookup order. For
example, a directive to a namespace whose inline namespace contains
the found name yields `Udir(d), Inline(n)`, and a member of a nested
anonymous struct inside a namespace-scope anonymous union appends
`AnonRecord(union), AnonRecord(struct)` with `Route::found` set to the
leaf `Field` declaration rather than the injected `IndirectField`. On a
using-declaration row targeting a namespace-scope anonymous-union member,
the row's `entity` is the injected `IndirectField` while `Route::found` is
the leaf `Field`.

A `Qualified` route starts with the actual namespace `ns` named by the
qualifier. If the qualifier names an alias, the route starts at its
target and the qualifier row still names the alias. The translation
unit is the starting namespace of a component after a leading `::`,
including when a file-scope using-directive made that component visible.
For a component after a namespace splice such as `[:r:]::f`,
`WrittenRefs::specifier_namespace(id)` records the namespace named by
the splice independently of the lookup result. The path ends in the
namespace whose lookup table holds `Route::found`, including its
`UsingShadow` when present. An empty path means the declaration was
found in `ns` itself. Each declaration retained by lookup in an overload
or ambiguous set has its own route. Qualifier components and terminal
names each record the lookup of that component. A component looked up
in a class is outside this rule. A lookup miss, including one in a
qualified redeclaration or a namespace-qualified friend function
declarator (WP-4156), has a complete empty route set.
Namespace-qualified operator and literal-operator declarator-ids
capture the same pre-insertion namespace lookup as identifier
declarator-ids (WP-4535). The terminal route starts at the nominated
namespace, and any using-directive that made a qualifier component
visible stays on that component's route. Conversion functions,
constructors and destructors keep those namespace routes on their
qualifier components, as ordinary class members do.
Unknown paths for declarations that lookup found make the set incomplete.
For a dependent name with a known namespace qualifier, the pattern has
one route per declaration in its definition-time found set. A selected
specialization or substitution retains those routes when the selected
declaration is from that set.

A `Member` route starts at the first declaration of the class named by
the type-valued qualifier. It can point to a declaration in a base
class or to a using-shadow. The qualifier link and source location
still describe what was written. A type splice therefore keeps
`q=specifier` and has a `Member` route, while a namespace splice has a
`Qualified` route. Pack indexing keeps the link to the written pack
name and marks that entry with `REF_PACK_INDEX_QUALIFIER`. An ordinary
pack expansion such as `Ts::member...` keeps its ordinary class-name
qualification. The class qualifier's candidates are verified in the lookup
context. If substitution is needed to resolve the class, the
per-specialization and keyed rows record its member routes when the
result becomes known.

`WrittenRefs::route_selected(id, &Route)` is true when the route names
a declaration selected by the row. Because a using-declarator introduces
every declaration its lookup found ([namespace.udecl]/1), a `using-decl`
row with a complete, unambiguous route set and a resolved entity marks
every route in its route set selected (WP-4236, for downstream
refactoring tooling). For all other roles, a route to the exact raw
declaration takes precedence when available, including a selected
using-shadow; otherwise the query compares declaration identities across
redeclarations, looking through shadows and relating a specialization
to the template found by lookup. The row's existing `found` value stays
as specified in §18.7. A dependent row without a selected entity and any
ambiguous lookup report false for every route, even when parsing chose a
recovery declaration. The corresponding queries for specialization and
substitution rows are `spec_route_selected` and `subst_route_selected`.

An `Ordinary` route retains its `scope` and `udir` description. Its
`path` records the ordered namespace steps, including the directives
in `udir` even when there are no inline or anonymous-record steps.
Unqualified namespace name lookup records every distinct route to each
retained declaration, with the same scope and path rules as ordinary
function lookup. Unqualified references to namespace-scope
anonymous-union members (including non-static anonymous unions in
unnamed namespaces and nested anonymous structs/unions inside them)
record their ordinary routes with `Route::found` equal to the member
`Field` and trailing `QualStep::AnonRecord` steps (WP-4290); class-scope
and block-scope anonymous-union member lookups remain outside namespace
route scope (`RouteState::NotInScope`), like other class and local
variable lookups. A namespace alias retains its own identity even when
another alias or a namespace declaration denotes the same namespace.
Both ordinary and qualified route sets preserve those distinct
candidates. Selection matches the declaration selected by the row,
including an alias independently of its target. An unnamed namespace's
implicit using-directive is a `Udir(d)` step with `DeclFlags::IMPLICIT`
set on `d`. The dump prints a qualified route as
`qual(<ns>-><found>)` and includes `,steps=udir:<target>@<l:c>>inline:<ns>@<l:c>>anon:<tag>@<l:c>`
before the arrow for nonempty paths. Ordinary routes with inline or
anonymous-record steps append the same field after any existing `udir=`
field. Directive-only ordinary routes show their steps in `udir=`. PCH
and BMI carry the path steps (including namespace-scope anonymous unions
in declaration images) and remap their declaration IDs.

**Directive paths (WP-3961).** `UdirPath` is `One(DeclId)` for a path
of one directive or `Chain(UdirChainId)` for two or more; the table
interns chains (`WrittenRefs::intern_udir_path`, `udir_chain`), and
`WrittenRefs::udir_path(&UdirPath)` / `route_udirs(&Route) -> &[DeclId]`
give the directives as one slice either way (empty for a route without
directives). A path lists its directives in order: the first is active in
a scope of the lookup ([basic.lookup.unqual]/2: a block scope or a
namespace scope the lookup point is in, the namespace's inline namespace
set included), each later one inhabits the namespace (or one of its
inline namespaces) that the one before it nominates
([namespace.udir]/4), and the last nominates the namespace whose lookup
table holds `found`. The rules:

- **One route per path.** Every distinct path that makes `found` visible
  where the lookup stopped gets its own route: two directives nominating
  the same namespace (in one scope, as a source file and a file it
  includes both write; in a block scope and an enclosing namespace; in a
  namespace and one of its inline namespaces) give two routes, a diamond
  (two paths into one namespace) gives one route per path, and a step
  whose namespace holds several directives nominating the next
  namespace multiplies the paths through it. Identical paths (the same
  directives, as when an inline namespace's directive is seen from the
  namespace itself and from the inline namespace) give one route.
- **Simple paths.** A path visits each namespace at most once, so a cycle
  of directives (`p` nominates `q`, `q` nominates `p`) ends the walk and
  adds no route beyond the paths without the cycle.
- **Scope ([namespace.udir]/2, [basic.lookup.unqual]/3).** `scope` is the
  nearest namespace (or the translation unit) enclosing both the
  nominated namespace holding `found` and the namespace that stands for
  the first directive's scope. For a block-scope directive, that is the
  innermost namespace lexically enclosing the directive, including in an
  out-of-line definition whose body also searches its semantic namespace.
  A lambda in the declarator or initializer of a qualified namespace
  member uses the qualifier as its innermost namespace.
  For a chain, a directive reached transitively is active in the scope of
  the first directive. A path counts only when the namespace scope where
  lookup stopped encloses its `scope`. A path whose names appear farther
  out was never searched.
- **Order.** Routes without directives come first, in lookup order;
  then the directive routes, sorted by their paths compared directive by
  directive in declaration order (the order the directives were
  declared in the translation unit, a precompiled prefix's and an
  imported unit's before the importer's own).
- **Fail closed (C5).** Route collection clears `ROUTES_COMPLETE` when a
  step's namespace holds no directive nominating the next namespace (a
  directive the walk saw but whose declaration is not in the AST), and
  when the paths exceed `MAX_UDIR_PATH_STEPS` (2^18 arrivals visited
  plus directives written; a lattice of diamonds has exponentially many
  paths).
- **Cost.** The walk records the directive graph it explores (one edge
  per directive table entry it pops) only when provenance is asked for,
  and keeps it only when the scope it stopped in has a directive hit.
  Route collection indexes that graph once, enumerates the simple paths
  backwards from the hit's namespace, and maps each step to directive
  declarations through a per-namespace index built by one scan of the
  namespace's members and extended as directives are declared
  (`note_udir_decl`): linear in the directives on the paths it reports.
  `crates/kiln_parse/tests/written_refs.rs`
  (`udir_path_routes_scale_linearly`) checks a star of 1000 namespaces
  each nominating one hub (1000 two-directive routes), 1000 directives
  to one namespace in one scope (1000 one-directive routes) and a chain
  of 1000 directives (one 1000-directive route), each whole compile under
  one second in a debug build. The unqualified walk itself
  (`visible_using_directives`) indexes the namespaces it has reached by
  hash once there are more than 16 and takes the entries consumed at a
  scope in one stable pass; both were linear per directive before, so a
  scope with N directives cost O(N^2) per lookup. An unqualified lookup
  still visits every directive in scope, so N unqualified namespace
  names in N directives of one scope cost O(N^2) overall (the test's
  file-scope directives are written `using namespace ::n;`).
- **Dump.** A one-directive route prints `udir=<ns>@<l:c>` as before
  WP-3961; a chain prints its directives joined by `>`:
  `ord(<scope>,udir=<ns1>@<l:c>><ns2>@<l:c>->found)` (§18.7.5). A client
  of the API tells them apart by the `UdirPath` variant or by the length
  of `route_udirs`.

**A written reference's first path (WP-4004).** `Ast::udir_path(id) ->
&[DeclId]` gives one verified path even for an entry outside the scope
of route sets. This includes type, variable and namespace names, as well
as a qualified lookup that follows directives in the scope named by its
qualifier ([namespace.qual]/2). Its first directive is active at the
unqualified lookup site or in the namespace named by the qualifier.
Later directives and the last nominated namespace follow `UdirPath`'s
ordering above. Inline visibility alone adds no directive. An unnamed
namespace's implicit using-directive appears in the path when lookup
follows it. For example, a lookup in `legacy` that uses a directive to
`x` and finds a member of an unnamed namespace in `x` records the
written directive followed by the implicit one. The terminal
`using_directive(id)` can name that implicit directive.

The row uses the first eligible directive chain in lookup discovery
order to the declaration returned by lookup. The final nominated
namespace's table holds `found`, including its using-shadow, or a
redeclaration of `found` when module visibility selected an earlier
one. A directly found declaration needs no directive. If provenance
has no exact declaration match, the search uses the canonical entity.
When the lookup table coalesces duplicate directives to one nominee,
the path uses the earliest matching directive of that step's holder.
Overload resolution selects the path recorded for the winner at the
written name.
`WrittenRefs::pattern_udir_path(id, candidate)` looks up a dependent
pattern's candidate by its canonical declaration, and
`Ast::spec_udir_path` and `Ast::subst_udir_path` expose the corresponding
path for a selected specialization or substitution row.

`Ast::udir_path_status` returns `Absent`, `Complete(UdirPath)`, or
`FailClosed`. `Complete` requires every directive to be verified. Both
`Absent` and `FailClosed` give the empty slice. The specialization and
substitution queries have corresponding status methods. An exhaustive
route set can be incomplete because it reached its cap while the first
path is complete. First arrivals are selected before enumerating all
routes. A missing step in the first path makes that row fail closed even
if the final directive is known. The original terminal directive and
`WrittenRefs::udir_path(&UdirPath)` remain available as before.

Entry paths and per-candidate paths use cold provenance storage and share
the interned chain table with route sets. PCH and declaration images carry
the path status and remap every directive ID. The `udir_paths` parser
tests cover discovery order, qualified and block lookup, overload and
dependent selection, first paths with and without the exhaustive cap,
and a failed verification. The driver written-reference carriage suite
compares the paths across declaration-image import and replay.

`found` is the visible declaration as lookup returned it, **before
shadows are stripped** and without collapsing redeclarations across
scopes via `first`: the `UsingShadow` when there is one (including when
the selected entity is a function template specialization), or the
visible redeclaration in the lookup scope (for example, an `extern "C"`
redeclaration in the associated namespace or a block-local `extern`
function declaration). Specifically, after the redeclaration forms of
§4.4 (WP-4235):

- After a **qualified redeclaration or definition** at file scope or in an
  enclosing namespace's opening (functions, variables, classes, opaque
  enumerations, and templates of each — including entities inside an inline
  namespace of the qualifier and qualified variable template-ids whose
  `DeclRefExtra::found_decl` names the canonical template), qualified lookup
  into the namespace (and, for function names, unqualified lookup inside it)
  reports the **latest visible redeclaration** in the entity's namespace lookup
  table at the lookup point (whether the qualified definition itself or a later
  redeclaration), preserving any inline-namespace route step (`L -> v1 -> x`).
- After a **friend redeclaration** of an already-declared namespace-scope
  entity (`friend int f();`), both ordinary and qualified lookup report the
  **earlier namespace-scope declaration** (the friend redeclaration does not
  replace the namespace lookup table's entry). An ADL lookup finding a
  first-declared hidden friend (`RouteKind::AdlFriend`) reports the hidden
  friend declaration itself.
- After a **block-scope function declaration** (`int f();` inside function
  `g`), unqualified lookup inside the block
  (`RouteKind::Ordinary { scope: g, .. }`) reports the **block-scope
  declaration itself** (whose `prev` links to any visible namespace-scope
  declaration); qualified lookup into the namespace (`N::f()`) reports the
  namespace-scope declaration.

**Agreement with `FoundDecl::found` (WP-4083).** `FoundDecl::found` in
`found_at_definition` (§18.12.3) and in `OperSearch` (§18.13.10) follows
the exact same rule as `Route::found` (the visible declaration lookup
actually saw at that point, without collapsing redeclarations via
`first`). Consequently, wherever both exist for the same entity:

- For every dependent entry with `found_at_definition(id) == Some(S)` and
  every element `fd` in `S.decls`, `fd.decl == Ast::first(Ast::strip_shadow(fd.found))`.
- Whenever an `Ordinary` `Route` exists for `fd.decl` — on the pattern's
  cached `pattern_ord_routes(id, fd.decl)` or on a `SpecRef` / `SubstRef`
  row of `id` — `FoundDecl::found == Route::found` (when multiple scopes
  expose distinct redeclarations of the same entity in separate `Ordinary`
  routes, `FoundDecl::found` equals one of those `Route::found`
  declarations).
- Whenever an `OperSearch` ADL `FoundDecl` and an `AdlNamespace` /
  `AdlFriend` `Route` exist for the same entity on a row,
  `FoundDecl::found == Route::found` (likewise membership when multiple
  associated namespaces expose distinct redeclarations).

The invariant is swept over the written-reference corpus, the pinned
conformance directories, and `<bits/stdc++.h>` by
`routes_and_bringers_satisfy_invariants` /
`found_decl_matches_route_found_on_redeclarations` in
`crates/kiln_parse/tests/written_refs_accounting.rs`, with targeted and
PCH/BMI round-trip tests in `written_refs.rs`
(`found_at_definition_records_visible_redeclaration`) and
`written_refs_carry.rs`
(`found_decl_redecl_round_trips_through_pch_and_module_image`).

- **C1:** a complete set for qualified namespace lookup, class lookup
  through a type-valued specifier, or unqualified lookup of a namespace or
  alias is non-empty when lookup found a declaration, and empty for a
  miss. A complete non-function route set for an unqualified name reached
  through a directive includes at least one ordinary route through such a
  directive. Unqualified uses of namespace-scope anonymous-union members
  also have non-empty complete sets. Other complete sets are non-empty iff
  a non-member function was selected. A member function or operator found
  by those lookups, or a built-in candidate, gives empty `routes` with
  `ROUTES_COMPLETE` set.
- **C2:** a qualified namespace route set records one verified path to each
  raw declaration that lookup retained. When lookup coalesces declarations
  of the same entity from several nominated namespaces, it keeps the
  declaration contributed by the last such directive in its walk.
  The path is conservative: it certifies that declaration and makes
  no claim about discarded paths. A member route set records each raw
  declaration the class lookup retained. An ordinary or ADL route set
  lists every distinct route. The same
  function found in multiple associated namespaces, or by both ordinary
  lookup and ADL, or through multiple using-directives / friend classes
  gets one `Route` per distinct route.
  Ordinary type lookup also keeps the routes to distinct declarations
  that designate the same canonical type, such as a class declaration
  and a typedef-name introduced by different directives (WP-4536).
- **C3:** for a non-member function with `ROUTES_COMPLETE`: `how == Adl`
  iff there is no `Ordinary` route (and at least one ADL route);
  `how == Both` iff routes of both kinds exist; `how == Unqualified` iff
  at least one `Ordinary` route and no ADL route exist.
- **C4:** for `AdlNamespace { ns }`, `ns` is in `adl_set.namespaces()`
  and is the exact namespace declaring `found` (for a shadow, the
  namespace of the using-declaration; a function declared in an inline
  namespace `v1` gets no second route through its enclosing namespace).
  For `AdlFriend { class }`, `class` is in `adl_set.classes()`. For
  `Ordinary { scope, udir, path }`, when `udir` is `Some`, every directive of
  the path is a `UsingDirective`, the last one's nominated namespace
  encloses `found` (up to inline namespaces), each earlier one nominates
  the namespace (up to inline namespaces) holding the next, and `scope`
  is a namespace or translation unit enclosing the last nominated
  namespace; when `udir` is `None`,
  `scope` is the namespace/translation unit enclosing `found` (up to
  inline namespaces) or the function lexically owning block-local
  `found`. A `Qualified { ns, path }` follows the path from `ns` to the
  actual namespace lookup table that contains `found`. For
  `Member { class }`, `found` is a member of that class or one of its
  bases.
- **C5:** each interned route set carries `ROUTES_COMPLETE` (`u8 = 1`),
  queried via `routes_complete(id)`, `spec_routes_complete(row)`,
  `subst_routes_complete(row)`, and `token_less_routes_complete(row)`.
  **Fail closed:** if a route cannot be computed exactly, `ROUTES_COMPLETE`
  is left clear and no partial list is marked complete. The cases that
  remain (WP-3961 completed directive chains and several directives to
  one namespace): a dependent token-less selection whose
  definition-context ordinary walk provenance was not stored (some
  `operator co_await` and defaulted-comparison rows),
  an ordinary lookup that stopped in a class scope, a member lookup
  whose candidates cannot be verified in the class, a directive path
  step that maps to no directive declaration, and directive paths past
  `MAX_UDIR_PATH_STEPS` ("Directive paths" above).
  `route_state` (and its `spec_`/`subst_`/`token_less_` variants) reads
  this three-valued (WP-3959): `Complete` when the flag is set,
  `Incomplete` when a set is present without it, and `NotInScope` when
  the row has no set, which by §18.16.1 is never a hole. Because every
  in-scope row has a set, C1–C4 apply to every complete in-scope row
  rather than to whichever rows happened to get one.
  `ROUTES_AMBIGUOUS` (`u8 = 2`) records an ambiguous qualified lookup.
  A complete ambiguous set records the candidates reached by lookup
  and gives no selected route.
- **C6:** a rewritten or reversed comparison carries the routes of the
  rewritten name's lookup (`operator==` or `operator<=>`), and the row
  carries `REF_REWRITTEN` (and `REF_REVERSED` when reversed).

**Defaulted comparisons** (WP-3957). A defaulted comparison's
subobject comparisons use the unqualified operator lookups of its
definition context ([class.compare.default]/1), captured at its
`= default` (`CompareState::lookups`, clang's
`lookupOperatorsForDefaultedFunction`) and possibly analyzed much later
(at the class's completion, or at a first use elsewhere). While written
references are recorded, the same capture keeps, for each non-member
function it found, the `Ordinary` routes and the direct using-directive
that walk gave (`CompareState::ord_routes`, `CmpOrdRoutes`: the
function's lookup key, `udir`, `complete`, `routes`; carried in PCH
snapshots with the sema state). A `DefaultedCmpMember` row whose
operator was found by ordinary lookup takes its `Ordinary` routes and
`udir` from there, so they are what an operator expression written at
the `= default` gets: complete through a using-declaration, a direct
using-directive or a using-directive chain (`UdirPath::Chain`, WP-3961;
also for the implicit `==` of a defaulted `<=>`, which shares the
`<=>`'s capture). A secondary comparison's rewritten `<=>` or
`==` takes the same path; in a valid program it is found by
argument-dependent lookup alone (with clang, a candidate ordinary lookup
finds there is the best match without rewriting, which deletes the
function, [class.compare.secondary]/2), so its routes are `adl-*`.
A class template specialization's defaulted comparison is analyzed
inside its instantiation, whose ordinary walk runs in the template's
scopes, and gets its routes from that walk as before. Fail closed: a
capture made with written references off (a prefix built without them)
or carried in a module image (`ord_routes` is not in the image) leaves
the row `routes=incomplete`, as does a winner the stored walk did not
find. A dependent range-for's operators (`OperSetId` of the
definition, no walk provenance) still fail closed in its
specializations.

#### 18.16.5 Storage, API, carriage and cost

- **Storage.** `WrittenRef` stays 28 bytes: `routes: Option<RouteSetId>`
  lives in `RefExtra` alongside `adl`. `SpecRef` (36 B), `SubstRef`
  (32 B), and `TokenLessSelection` (48 B since WP-3957) carry `routes: Option<RouteSetId>`
  inline. Route sets are interned by `(flags, names, routes)` into
  `WrittenRefs::{route_sets, route_names, route_items, route_index}`.
  Definition-time ordinary routes for dependent names and operators are
  cached in `WrittenRefs::spec_ord_routes` so template instantiations can
  combine them with live ADL routes without re-walking the wrong scope;
  a defaulted comparison's in `CompareState::ord_routes` (§18.16.4,
  WP-3957).
- **Public API.** On `WrittenRefs`: `lookup_names`, `routes`,
  `route_flags`, `routes_complete`, `route_state` (WP-3959, §18.16.1),
  plus `spec_*`, `subst_*`, and
  `token_less_*` variants (and `Ast::token_less_*` forwarders); on
  `AdlSet`: `namespace_bringers`, `bringers`, `namespaces_with_bringers`.
- **PCH & BMI carriage.** `WrittenRefsSection` carries `AdlSet` bringer
  slices, `route_sets`, `route_names`, `route_items`, and
  `spec_ord_routes` (`FORMAT_VERSION` 217, validating A1 bringer spans,
  route flags, intern uniqueness, and id bounds; since WP-3961
  `FORMAT_VERSION` 225 also carries the directive chains `udir_chains` /
  `udir_chain_items`, validated as in-range spans of two or more
  directives interned once, every `UdirPath::Chain` of a route in range).
  The module image `refs` section carries `AdlSetRec` bringers,
  `route_strings`, `route_sets`, `spec_ord_routes`, and per-row `routes`
  indices (`IMAGE_VERSION` 120; since WP-3961, 123, `route_chains` after
  `route_strings` and route tag 3 for an `Ordinary` route through a
  chain, `b` its index). WP-4537 carries `Member` in PCH format 258
  and as image format 145 route tag 5. Both validate the class
  declaration used by the route.
- **Cost.** Measured on `#include <bits/stdc++.h>` (`-fsyntax-only
  -std=c++26`, harness profile) against the pre-WP-3885 baseline
  (`06efadd70`):
  - **Off (baseline vs WP-3885):** tracked heap is byte-identical
    (`43,754,412` B live, `65,065,415` B reserved); `valgrind --tool=callgrind`
    instruction count is `10,793,181,536` Ir (baseline) vs
    `10,760,829,180` Ir (WP-3885, `-0.30%`); median wall/user time
    `1.41 s / 1.37 s` vs `1.41 s / 1.32 s`; peak RSS `92,564 KB` vs
    `92,568 KB`.
  - **On (`-fkiln-written-refs`, baseline vs WP-3885):** `written_refs`
    live heap grows from `14,608,220` to `18,966,092` B (`+4,357,872` B;
    total live `58,362,632` -> `62,720,504` B; peak RSS `106,384 KB` ->
    `110,892 KB`; `13,524` rows with `routes=`, `13,523` complete,
    `2,397` with `adl-bring=`, `1,098` with `names=`). Because ordinary
    provenance is reused directly from the original lookup with no
    re-walk (also removing the pre-existing operator re-walk in
    `note_written_oper_call`), `callgrind` instruction count drops from
    `15,486,318,780` Ir (baseline on, `+43.5%` over off) to
    `12,600,425,489` Ir (WP-3885 on, `+17.1%` over off, `-18.6%` vs
    baseline on); median wall/user time `1.72 s / 1.68 s` ->
    `1.62 s / 1.57 s`.
- **Tests.** `crates/kiln_ast/src/written_refs_carry.rs`
  (`adl_bringers_and_routes_round_trip_and_validate`),
  `crates/kiln_sema/src/bmi_image/refs.rs` (`written_refs_section`,
  `written_refs_section_is_validated`),
  `crates/kiln_parse/tests/written_refs.rs`
  (`wp3885_lookup_routes_and_bringers_through_the_api`,
  `wp3885_subst_keys_direct_calls_and_fail_closed`,
  `wp3885_block_scope_ordinary_routes_and_extern_c_redecl`,
  `noncall_function_references_share_ordinary_lookup_routes`,
  `noncall_template_ids_keep_only_proven_routes`),
  `crates/kiln_parse/tests/written_refs_accounting.rs`
  (`routes_and_bringers_satisfy_invariants` verifying A1, A2, C1, C3, C4
  including `Ordinary` scopes with 0 violations across 941 TUs / 2,140
  ADL sets / 3,639 complete route sets, plus the presence invariant P of
  §18.16.1 (WP-3959: 0 violations across 951 TUs / 1,882 call and
  operator rows; before the fix 4 rows of unqualified calls in the corpus,
  in `temp.inst/constexpr-mutual-recursion.cpp` and
  `temp.friend/friend-template-body-names-own-specialization.cpp`, and
  16 in `<bits/stdc++.h>`);
  `routes_and_bringers_satisfy_invariants_in_the_standard_library`,
  ignored, the same over `<bits/stdc++.h>` or `KILN_REFS_TU` with the
  host's libstdc++; and
  `routes_and_bringers_block_scope_and_extern_c_invariants`),
  `crates/kiln_ast/src/written_refs.rs` (`route_state_is_three_valued`,
  `a_watched_set_keeps_its_rows_across_nested_resolutions`),
  `crates/kiln_driver/tests/written_refs_carry.rs`
  (`adl_routes_and_bringers_round_trip_through_pch`,
  `adl_routes_and_bringers_round_trip_through_module_image`),
  `tests/conformance/written_refs/adl-routes.cpp`,
  `tests/conformance/written_refs/noncall-function-routes.cpp`, and
  `tests/conformance/written_refs/kd1-routes*.cpp` (WP-3959: one golden
  at C++17 and C++20, through `#include`, `-include` and a PCH). Directive paths
  (WP-3961): `crates/kiln_ast/src/written_refs_carry.rs`
  (`udir_chains_round_trip_and_validate`),
  `crates/kiln_parse/tests/written_refs.rs`
  (`transitive_and_multi_path_using_directive_routes_are_complete`,
  `udir_path_routes_scale_linearly`), the C4 path checks of
  `routes_and_bringers_satisfy_invariants`, and
  `tests/conformance/written_refs/udir-paths-*.cpp` (two directives, two-
  and three-directive chains, a diamond, a cycle, block-scope, enclosing
  and inline-namespace directives, and dependent calls in a function
  template, a class template and a block scope, with one golden for a
  textual include and a precompiled header and one for a module image
  and its replay), `udir-chains.cpp` and `inst-udir.cpp`.
  Qualified routes (WP-4142) are covered by
  `tests/conformance/written_refs/qualified-route-*.cpp`,
  `tests/conformance/basic.splice/qualified-route-splice.cpp`, and
  `route_presence_checks_reflected_namespace_specifiers` in
  `written_refs_accounting.rs`.
  Unqualified namespace routes and distinct qualified aliases
  (WP-4163) are covered by `ordinary-namespace-alias-paths.cpp`,
  `ordinary-namespace-routes.cpp`, `qualified-route-distinct-aliases.cpp`,
  and the namespace presence checks in `written_refs_accounting.rs`.
  `ordinary-entity-udir.cpp` (WP-4536) covers types in functional casts
  and qualifiers, unscoped enumerators, and a function reached by both
  ordinary lookup and ADL. It also pins multiple paths to one type alias.

### 18.17 Lookup-time marks (WP-3918)

A client that asks "would this name still find the same declaration if
the declarations around it changed" (a renamer checking for capture, a
mover checking that a name stays visible) has to re-run the name's
lookup as it ran: with the declarations that existed then, not the
finished unit's. Kiln's declaration arena only grows, in declaration
order, so the point a lookup ran is one number: how many declarations
the unit held. This stage records that number per row, a bit for the
one lookup input the number does not capture (a block-scope
using-directive), and the unit's using-directives in order. It records
only; re-running a lookup at a mark is a later stage's.

Opt-in under the table: `ParseOptions::written_ref_marks` (the driver's
`-fkiln-written-ref-marks`, which sets `-fkiln-written-refs`;
`FrontEndOptions::written_ref_marks`; spec/driver.md). Off (the
sub-switch or the table off) nothing in this section allocates, every
lookup site tests one bool (`LookupMarks::on`), `Ast::memory()` has no
row for it, and the snapshot section's rows and the image are those of
a compiler without it, and so is the dump. Storage:
`kiln_ast::written_refs` (`written_refs_marks.rs`); the marks are taken
by sema
(`kiln_sema::written_marks`).

#### 18.17.1 The mark

A row's **lookup-time mark** is `Ast::decls.len()` when kiln ran the
lookup that made the row.

> **Reading a mark: `<=`.** `DeclId`s are 1-based (`DeclId::index()`
> of the first declaration is 1), so a declaration `d` existed when the
> lookup ran exactly when **`d.index() <= mark`**. A mark is a count,
> not the last id: `<` would drop the newest admitted declaration.
> Every declaration a row's lookup found satisfies it
> (`found_decl.index() <= mark`; checked on the corpus).

It is taken inside the call that runs the lookup
(not where the row is built, which may be later), and read as
`WrittenRefs::mark_of(id) -> LookupMark`:

| variant | meaning |
|---|---|
| `At { decls, block_directive }` | the lookup ran with `decls` declarations; `block_directive` is §18.17.2's bit |
| `NoContext` | the row was made without a lookup, or without a mark (below) |
| `Imported` | the row came from a module image (§18.17.5) |

Stored as one `u32` per main row (`marks.rows`, parallel to the
entries): bit 31 is `MARK_BLOCK_DIRECTIVE_VISIBLE`; the value bits hold
the count, with `MARK_NO_CONTEXT` (`0x7FFF_FFFF`) and `MARK_IMPORTED`
(`0x7FFF_FFFE`) reserved and counts clamped to `MARK_MAX`
(`0x7FFF_FFFD`). `LookupMark::encode`/`decode` convert.

Which lookup is a row's:

- **The window.** The parser reports the end of each token it consumes
  and of the token it is then at (`Sema::note_token_end`, from
  `Parser::bump`). A lookup (`lookup_in_dn`, `lookup_name_scoped`,
  `lookup_name_provenance`, whose walk keeps §18.7.1's provenance: a
  user-defined literal's literal operator, a named
  operator-function-id, a template-id's name; `lookup_in_class_dn`, a
  non-dependent qualified walk, the parser's classification) notes its
  mark under the end of the current token, of the last consumed token
  and of the token before that one (a
  nested-name-specifier's name is looked up once its `::` is consumed).
  A lookup the parser's lookahead runs for a name ahead (tentative
  parsing, `scan_name_walk`) notes under that name's end only
  (`Sema::set_lookahead_key`), and so do two lookups that run while the
  parser is not at their name: a nested-name-specifier's member
  template named after `template` (`X<char>::template M<int>::k`,
  classified while the parser is still at `template`) and a class
  member access's `.template h<args>`, looked up once its template
  arguments are parsed. Each note has a tier, weakest first:
  `At` (the current token, or a lookahead's name), `Before` (the token
  before the last consumed one) and `Consumed` (the last consumed
  token). A note replaces one of a lower tier; at the same tier `At` and
  `Consumed` replace and `Before` does not. So the lookup that ran once
  the parser consumed a name overrides any that ran while the parser
  was at it or looking ahead at it: a name after a template-id
  (`X<int>::Y::z`) is classified ahead of its `::` and looked up again
  once the `::` is consumed, after `X<int>` is instantiated, and takes
  the later mark (`marks-nns.cpp`). A builtin function declared on its
  first use (`Sema::lookup_builtin`) notes again once declared, so the
  mark admits it. A row takes the note under the end of its range.
- **Own notes.** A lookup that runs once the parser has left its token
  notes under the token's start (`Sema::note_lookup_mark_at`): an
  operator's lookup (`try_overloaded_operator`, a dependent operator's
  definition-context lookup, `operator->`, the allocation and
  deallocation functions of `new` and `delete`; taken once their
  candidate searches ran, which may declare an implicit member they
  find), a designator's
  (`Sema::mark_written_ref_now`), a fold's (re-keyed from its `(` to
  each operator token), and a declarator-id's or elaborated name's
  redeclaration lookup, which runs once the declarator is complete
  (`act_on_declarator` for a qualified, friend or explicit
  specialization/instantiation declarator, `act_on_friend`,
  `act_on_tag_qual`; the parser brackets the declarator's rows with
  `Sema::begin_declarator_ref`/`end_declarator_ref`, so the rows of the
  declarator-id take its mark), and a lambda capture's (marked when its
  row is recorded, right after the lookup). Operator and designator
  rows take only their own notes; the window notes at their end are
  their operands'. An own note is read, not taken: a rewritten
  comparison's two rows at one operator (§18.13) share its lookup.
  While an operator's or `->`'s candidate search runs, the window takes
  no notes (it is not at a name).
  A name resolved by rebuilding an out-of-line member's leading type
  gets the mark of the rebuilt lookup (§18.9.1).
- **Not noted.** Lookups inside an instantiation frame (the parser is
  not at their names) and the table's own re-walks (`written_walk`,
  `fill_written_provenance`). Notes no row took
  are dropped at the end of each top-level declaration
  (`Sema::end_ref_mark_notes`), so the notes held at once stay bounded
  by one declaration's names.

**(a) Complete-class contexts.** A member function body and a default
member initializer ([class.mem.general]/7), like the other
complete-class contexts kiln parses late, are parsed when the outermost
enclosing class is complete; their names' lookups run then, so their
marks are
at the outermost class's end, after every member, also in a nested
class (`marks-order.cpp`).

**(b) Per-specialization rows.** A dependent name's main row has the
template definition's mark (its ordinary, definition-context lookup,
§18.12). Its per-specialization rows (§18.9) add the instantiation's
argument-dependent lookup mark, read as `spec_mark_of(sid)`: the
declaration count when that instantiation ran ADL for it, before
overload resolution and what it instantiates (`AdlFacts::decls`: for a
call taken in `adl_lookup_explained`; for an operator, when the
instantiation's operator lookup ran ADL (`Sema::note_oper_adl` in
`oper_set`, read by the explaining search `written_oper_search` at the
same operator token), or else when that search starts), `NoContext`
when it ran none. A client re-runs the ordinary part at the definition's
mark and ADL at the instantiation's ([temp.dep.candidate]). The first
ADL mark a row gets is kept. Stored as one `u32` per per-specialization
row (`marks.spec_rows`, without bit 31).

**NoContext.** Never an invented mark: a row gets `NoContext` when no
lookup made it or no note reached it. By construction:

- labels (a label is not found by name lookup);
- a dependent row whose qualifier is dependent (a `decltype`/splice
  specifier, or a dependent nested-name-specifier component): no lookup
  ran at the definition (`Sema::written_qualifier_dependent`);
- a dependent member access and other dependent rows whose name is
  looked up only per specialization;
- a row from a prefix snapshot made without marks (§18.17.5).

The few rows made by a lookup that still lack a note are listed in the
cost paragraph (§18.17.5).

#### 18.17.2 The block-directive bit

`MARK_BLOCK_DIRECTIVE_VISIBLE` is set when a block scope on sema's scope
stack holds a using-directive at the lookup ([namespace.udir]/2: such
a directive's nominated names are visible only to the rest of its
block). A namespace-scope directive leaves it clear: the directive
index and the mark decide its visibility. A client that sees the bit
re-runs the lookup in the block (the directive index has the block's
directives, `in=` the function that holds them). Not set on
per-specialization marks.

#### 18.17.3 The directive index

`WrittenRefs::directives() -> &[RefDirective]`: every `UsingDirective`
declaration of the unit written in the source, in declaration (arena)
order (the copy an instantiation makes in an instantiated function body
is left out: one made by an instantiation, §18.17.4; a directive in
an explicit specialization of a member of an implicit instantiation,
`template<> void X<int>::f() { using namespace n; }`, is written and
listed), built from the
arena when the parse ends (`Ast::build_ref_directives`, from
`finish_tu`). `RefDirective` (8 bytes) is `{ decl, scope }`: the
directive, whose mark is `decl.index()` (admitted at a lookup-time
mark `m` exactly when `decl.index() <= m`), and its scope: the
namespace (the translation unit for the global one), or, for a
block-scope directive, the innermost function, lambda or other
declaration whose body holds it (transparent contexts skipped).
`directive_is_block(i)` reads a bit set (one `u64` per 64 directives);
`directives_at(m)` is the admitted prefix (a binary search). The index
is rebuilt, not carried: a restored prefix's directives are in the
arena.

#### 18.17.4 The dump

With marks on, each main row of the dump (§18.6) ends with
` mark=<m>` and, with the bit, ` block-udir`; each per-specialization
row with an ADL mark ends with ` adl-mark=<m>`. `<m>` is `@<pos>`, the
position of the last declaration written in a source file at or below
the count (not implicit or injected, not in a system header, not made
by an instantiation or inside one), so a golden does not move when kiln
creates an implicit declaration; `start` when there is none; `none`
and `imported` for the two sentinels. "Made by an instantiation" is
exact: while marks are on, `Ast::begin_instantiation` and
`end_instantiation` record each outermost instantiation's run of new
declarations (`MarkTable::inst_decls`, merged when adjacent), which
holds what it injects or substitutes (an injected friend and its
template parameters, a requires-expression's parameters substituted for
a satisfaction check). Declarations from the point marks were turned
on (`MarkTable::runs_from`, set by `Sema::set_written_ref_marks`) are
judged by the runs alone, beside a declaration that is itself an
implicit instantiation or specialization (not an explicit one). A
restored prefix made without marks has no runs: its declarations are
judged by context, made by an instantiation when the semantic or
lexical context chain reaches an implicit instantiation before it
reaches an explicit specialization (of the class, or of a member: a
member of `template<> struct X<int>::Y`, a local of
`template<> void X<int>::f()`, is written although `X<int>` is
instantiated; the member `X<int>`'s instantiation made, which such a
specialization redeclares, is not). An implicit declaration (an implicit deduction guide's
parameters) is skipped too (`marks-inst.cpp`, `marks-udir.cpp`,
`written_ref_marks.rs` `a_prefix_without_runs_prints_marks_as_with_runs`).
With `KILN_WREF_RAW`, `#<n>:` precedes the position (the raw count),
and a main row with a mark adds ` found-decl=#<n>`, the index of the
declaration its lookup found (its `found`, else its entity), for the
§18.17.1 check. After the rows:

```
using-directive <pos> -> <namespace> in=<scope>|in=(tu) [block]
marks: <rows> rows, <no-context> no-context, <imported> imported, <directives> directives
```

one line per directive in index order, then the summary. Off, none of
these fields or lines print (`crates/kiln_driver/tests/written_ref_marks.rs`
`marks_leave_the_corpus_dump_unchanged`).

#### 18.17.5 Carriage, memory and cost

- **PCH snapshots.** `WrittenRefsSection` carries `marks_on`, `marks`,
  `spec_marks` and `inst_decls` (snapshot `FORMAT_VERSION` 227); a restore checks
  that the columns match the rows. A consumer that records marks
  continues the prefix's marks; one made without marks gives the
  prefix's rows `NoContext` (`mark=none`); a consumer that does not
  record marks drops them (and the dump's printer then skips the
  prefix's instantiation-made declarations by context alone). Marks are
  outside the PCH identity (either
  side may differ). The arena is restored as it was, so a restored
  mark means what it meant in the producer.
- **Module images.** The image carries no marks (`IMAGE_VERSION`
  unchanged): a merged row's marks would index the exporting unit's
  arena, which the importer does not have. Merged rows and their
  per-specialization rows get `Imported` (`mark=imported`).
- **Memory.** `Ast::memory()` row `written_refs.marks` (count: main
  rows; bytes of both columns, the index and its bits, and the
  instantiation runs), only when on;
  its bytes are not in the `written_refs` row. Sema's pending notes:
  row `sema.ref_mark_notes` (count: the most notes held at once).
- **Cost.** Measured with a release build, `-fsyntax-only`, on
  `#include <bits/stdc++.h>` (`-std=c++2c`) and on LLVM's
  `llvm/lib/IR/Instructions.cpp` (`-std=c++17 -fno-exceptions
  -fno-rtti`, its build's include paths):
  - Off: the `-fkiln-memory-report` output is byte-identical to the
    compiler without this stage on both inputs (re-checked against main
    `7445c40de`); with the table on and marks off its live bytes are
    identical and the `written_refs` row's reserved capacity differs by
    64 B and 2,512 B. CPU time is within the host's noise (median of 31
    interleaved runs: +2.1% and -1.9%).
  - On: `written_refs.marks` is `1,004,892` B live for `229,285` rows
    on `<bits/stdc++.h>` (4.38 B/row: 4 per row, the rest
    per-specialization marks, 26 directives and the instantiation runs)
    and `735,876` B for `146,898` rows on `Instructions.cpp` (5.01
    B/row, 4 directives); the pending notes peak at about 5,300
    (`sema.ref_mark_notes`, 90 KB reserved).
  - NoContext: `17,805` and `6,786` rows, all but 2 and 0 of them
    dependent rows with no definition-context lookup (dependent member
    access, dependent operators and qualified names). The rest, made by
    a lookup no note reaches, is a destructor template-id after `->` on
    a dependent object (`~_Rb_tree_node<_Val>`, 2): a known gap, tracked
    by WP-3932. (A nested-name-specifier's member template after
    `template`, `__allocator_traits_base::template __rebind<...>::`, is
    marked by its lookahead note, §18.17.1.)

Tests: `crates/kiln_ast/src/written_refs_carry.rs`
(`marks_encode_and_decode`, `marks_round_trip_and_are_validated`,
`directive_index_prefix_and_block_bits`),
`crates/kiln_driver/tests/written_ref_marks.rs` (the corpus with and
without marks, and with `KILN_WREF_RAW` no row whose `found-decl`
exceeds its mark; `mark=imported`; a prefix without marks, and its
PCH round trip's raw dump held to the same check), and
`tests/conformance/written_refs/marks-*.cpp` (`marks-order`: a name
before and after a later declaration, member bodies and a default
member initializer at the outermost class end, a lambda capture;
`marks-template`: a
definition mark and per-specialization `adl-mark`s; `marks-udir`:
block-scope and namespace-scope directives and the index;
`marks-no-context`: labels and dependent rows; `marks-nns`: a
nested-name-specifier name after a template-id, at namespace and block
scope, in a tentatively parsed declaration and in a declarator's
qualifier; `marks-inst`: the printer skipping instantiation-made
declarations; `marks-oper-names`: user-defined literals, named
operator-function-id calls and template-ids, unqualified and
qualified; `marks-pch` and `marks-pch-include`: a PCH round trip
against the same prefix as an `-include`), and `header-macro-span.cpp`
(the span fix, marks off).

## 19. The declaration-extent table (WP-2090)

An opt-in side table of the source extents of every declaration as
written. It serves tooling clients that rewrite source: remove, move,
rename or wrap a declaration, insert before or after one, or replace a
body, without re-lexing. `kiln_ast::decl_extents`; the field
`Ast::decl_extents`, read through `Ast::decl_extent(d)`. Parser helpers:
`kiln_parse::extents`.

### 19.1 Contract

- **Opt-in** (decided by measurement, §19.8: always on would cost a
  tenth of the AST's memory on `<bits/stdc++.h>` and a third on a TU of
  written declarations only, 48-51 bytes per row).
  `DeclExtents::is_on()` is false unless `ParseOptions::decl_extents`
  is set; the driver sets it for `-fkiln-decl-extents` and for
  `-fkiln-dump-decl-extents` (spec/driver.md).
  Off, every recording site costs one predictable branch and allocates
  nothing; the table is empty and `Ast::memory()` has no row for it.
  Producing the pending first token (§19.3) is a `Loc` move either way.
- **One row per declaration the parser parsed**, keyed by its `DeclId`,
  written where the parser consumed its tokens (never from a sema action,
  which also runs for implicit declarations and instantiations). A
  redeclaration is its own declaration and has its own row; so does each
  reopening of a namespace. The rows of a template and of its pattern
  (`FunctionTemplate`/`Function`, `ClassTemplate`/`CXXRecord`,
  `VarTemplate`/`Var`, `TypeAliasTemplate`/`TypeAlias`) are one shared
  row.
- **Keys** (WP-2470). Most redeclarations have a `DeclId` of their own.
  Some written declarations have none: the AST keeps them under the
  `DeclId` of the entity they redeclare or name, namely a repeated
  explicit specialization declaration of a class template
  (`template <> struct Q<int>;` twice, then its definition), a repeated
  partial specialization declaration, an opaque enumeration declaration
  repeated (`enum class E : int;` twice), an explicit instantiation of a
  class, function or variable specialization or of a member
  (`template struct S<int>;`, `template void t<int>(int);`,
  `template void t(short);`, `template int v<int>;`,
  `template void S<long>::m();`, `template int S<long>::sm;`, an
  explicit instantiation of a constructor) and an `extern template`
  declaration of any of these, and a label's definition (`l:`) after a
  GNU local label declaration of it (`__label__ l;`, WP-2630). A row is keyed by (`DeclId`, ordinal):
  the *n*th declaration of the entity written under that `DeclId` is its
  *n*th row, in source order, and no later declaration overwrites an
  earlier one's row. `get(d)` (and `Ast::decl_extent(d)`) is `d`'s last
  row, `rows_of(d)` every row of `d` in source order; a template sharing
  its pattern's row shares all of them. An explicit instantiation's row
  is keyed by the first declaration of the specialization it names (a
  function template specialization's, a static data member's of the
  class template specialization): the explicitly instantiated
  specialization when nothing declared it before, else the explicit
  specialization it names (which then has a row before it).
- **No row**: implicit declarations (special members and their
  parameters, implicit deduction guides, builtins, injected class names,
  a lambda's closure type and its members, a requires-expression's body,
  the scope of its parameters), instantiations and their members (a
  client maps a specialization to its pattern with `template_info` and
  reads the pattern's row) and every other copy a substitution makes of
  a written declaration (an instantiated function's parameters and
  locals, an expansion statement's copies of its body per element,
  [stmt.expand], a satisfaction check's requires-expression parameters),
  the parameter a `(void)` clause makes and drops, and the declarations
  an error recovery skipped. An elaborated-type-specifier that names a
  class or enumeration declared elsewhere declares nothing and adds no
  row ([dcl.type.elab]), qualified or not, and also when its qualifier
  names a class template specialization whose member lookup instantiates
  (`struct O<int>::S *p;`: the member is an instantiation, WP-2629); one
  that declares its class (`struct S *p;` with `S` undeclared,
  `friend class F;` with `F` undeclared) has the class's row.
  An explicit specialization and an explicit instantiation are written
  declarations: the row is the specialization's (or the member's, for
  `template void S<long>::m();`), its range that of the declaration that
  names it, with its own range, name and qualifier those of its
  declarator, as for any declarator (a class template's, in the
  class-specifier's place, those of its elaborated-type-specifier). An
  explicit instantiation of a function template without template
  arguments (`template void t(short);`, the specialization deduced,
  [temp.explicit]/8) has the name `t`. A friend declaration naming a
  specialization (`friend struct Q<int>;`) declares nothing new and
  adds none, whether the specialization has a row or is implicit
  (§19.5).
- **Read access** (all on `DeclExtents`): `is_on()`, `get(d)` (the last
  row), `rows_of(d)` (every row, in source order), `iter()` (every row,
  by declaration in `DeclId` order and a declaration's rows in source
  order, a shared row once per declaration), `len()` (rows, a shared
  row once),
  `module_decls()` (the module and import declarations' rows, §19.9),
  `namespace_head(d)`, `namespace_openings(d)`, `written_inline(d)`,
  `namespace_def(ast, d)`, `namespace_defs(ast)`, `verify_namespace_defs(ast)`
  (§19.4), `decl_file_range(d, sm)`, `decl_row_file_range(d, n, sm)`,
  `span_file_range(span, sm)` (§19.10),
  `dump(ast, sm, main)` (§19.7). Helpers on the row: `semi()` (the `;`
  as a span), `qualified_name()` (`[qual, name.hi)`), `prefix()` (the
  decl-specifier part shared by a declarator group).
- **Writes** go through `set(d, e)`, `entry(d)`, `share(alias, d)`,
  `push_module_decl(m)`, `set_namespace_head(d, h)` and `get_mut(d)`
  (no-ops when off; each writes `d`'s last row), `redeclare(d)` (a later declaration of `d` under the
  same `DeclId` begins: a new, empty last row; the parser's
  `ext_redecl`), `forget(d)`
  (a declaration the parse made and dropped), `mark()`/`truncate(mark)`
  (§19.6) and `shrink_to_fit()`, which the parser calls once the
  translation unit is parsed (after the end-of-unit instantiations,
  which add no rows), so the table holds no spare capacity (WP-2092,
  §19.8).

### 19.2 The row (44 bytes, a `size_of` unit test)

Every `Span` is `[start of its first token, end of its last token)` in
kiln token locations (§19.6). An absent part is `Span::INVALID` /
`Loc::INVALID`.

| field | type | meaning |
|---|---|---|
| `full` | `Span` (8) | the whole declaration, from its first token (§19.3) to its last; shared by every entity one declaration declares |
| `own` | `Span` (8) | the part that is this entity's alone: a declarator's init-declarator (declarator, initializer, bit-field width, pure-specifier, function body, `= default`/`= delete`); a tag's class-specifier, enum-specifier or elaborated-type-specifier when a decl-specifier-seq declares it; a using-declarator; a friend-type-specifier of a list; a parameter's declarator (empty, at its end, when abstract); `full` for everything else |
| `name` | `Span` (8) | the unqualified-id of the declarator-id or the declared name: `f`, `operator+`, `operator()`, `operator new[]`, `~T`, `operator int*` (a conversion-function-id with its type), `operator""_x`, `S<int>` (a specialization's template-id with its arguments), a namespace's own identifier; a using-directive's nominated namespace and a using-declaration's member name; invalid for an unnamed declaration |
| `qual` | `Loc` (4) | the start of the nested-name-specifier before `name` (a leading `::` included; for a nested namespace definition, §19.4); invalid when unqualified |
| `body` | `Span` (8) | a function body with its ctor-initializer and a function-try-block's handlers; the braces of a class, enumeration, namespace, linkage specification, `export` block or consteval block; `= default`, `= delete` (with its reason) or `= 0` |
| `specs_end` | `Loc` (4) | the end of the decl-specifier-seq (§19.5); invalid when there is none (a constructor, a namespace) |
| `end` | `DeclEnd` (1) | the last token: `Semi` (`;`, `semi()` gives its span), `Brace` (the `}` that ends the body, `full.hi == body.hi`) or `Other` (§19.3) |

Three padding bytes remain. 44 bytes for the row plus 4 bytes of index
per declaration up to the last one with a row, and 8 more per later row
of a declaration written more than once under one `DeclId` (§19.1).

**Written attributes** (WP-2541). An explicit instantiation of a
function, variable or class declares nothing (the specialization's
`SpecKind` stands for it), and sema merges its decl-specifier
attributes onto the specialization, whose attribute list then holds
them by the location of their names only (spec/sema.md "Explicit
instantiation attributes"). So the row of an explicit instantiation
also records every attribute written on it, merged or dropped (one
after the declarator, one an error drops), in source order, as a
`WrittenAttr`: its `AttrKind`, its `AttrSyntax`, and its `span` from its
name (a scoped one's scope) to the end of its last token (the `)` of
its arguments). `DeclExtents::row_attrs(d, n)` gives those of `d`'s
`n`th row (`rows_of` order); other rows have none. 16 bytes each (with
the row index); the dump appends ` attr=<Kind>@<range>` (clang's
attribute class name without `Attr`) to the row.

### 19.3 First and last tokens

The first token is that of the outermost construct the declaration
begins with: an attribute-specifier-seq (including a block declaration's
statement attributes), the `template` of the first template head
(explicit specialization heads `template<>` and the requires-clause after
a head included), `extern "C"` of a braceless linkage specification,
`export` of a braceless export declaration, `__extension__`, or else the
first decl-specifier or the declarator. The parser notes the pending
first token where a declaration begins (`ext_lead`); a prefix construct
keeps it; the construct that makes the declaration takes it
(`ext_begin`); a class body, a compound statement and a template
parameter list's nested declarations set it aside and restore it, so a
lambda or a class in a template head's default argument never takes the
outer one. A braceless `extern "C"` or `export` has its own row too, of
the same `full` as the declaration it contains.

The last token is the `;` of a simple declaration, member declaration,
alias, using-, static_assert, concept, namespace alias or
explicit-instantiation declaration, or the `}` of a function body (the
last handler's, for a function-try-block), a namespace, a braced linkage
specification, an `export` block or a consteval block. A class or
enumeration definition ends at the `;` of its declaration; its `own`
ends at its `}`. `Other`: parameters and template parameters (before the
`,`, `)` or `>`), enumerators (before the `,` or `}`), condition
declarations, exception declarations, for-range-declarations (the loop
variable of a range-based for or expansion statement ([stmt.ranged],
[stmt.expand]), up to its declarator: the range after `:` is not
part of it), init-captures (from their first token, `&`, `...` or the
name, to the initializer's last; the variable [expr.prim.lambda.capture]/6
declares), a requires-expression's parameters, a label (from its
attribute-specifier-seq, or else its identifier, to the `:`, or to the
last GNU attribute after it: `l: __attribute__((unused));`), a
postcondition's result name (its result-name-introducer, from the
identifier to the `:`, [dcl.contract.res]), access specifiers
(`public:`), and a declaration an error cut short. A GNU local label
declaration (`__label__ a, b;`) ends at its `;`; each label's `own` and
`name` are its identifier (WP-2630). The optional `;` after an in-class member function definition
is not part of it.

### 19.4 Namespaces

Each `namespace N { ... }` is one row of the namespace declaration it
opens (a reopening is a new declaration): `full` from `namespace` (or
`inline`, or an attribute) to the `}`, `body` the braces, `name` the
identifier. An anonymous namespace has no `name`. `namespace a::b::c {`
opens three namespaces with one brace pair: each gets a row with the same
`full` and `body`; its `name` is its own identifier, and `qual` of `b`
and `c` is the start of `a` (so `qualified_name()` of `c` is `a::b::c`).
An inline component (`a::inline b`) is the same. A namespace alias is
one row from `namespace` to `;` with `name` the alias.

**Headers and namespace-definition records** (WP-3850, WP-3875).
`NamespaceData::INLINE` is the namespace's inlineness, which an extension
takes from the original definition whether it repeats the keyword or not
([namespace.def.general]/3), so it cannot say which opening wrote `inline`;
a client that rewrites or indexes a header also needs its exact token shape
and lexical parent without re-lexing it. So each opening (each row above:
a plain opening, a reopening, the anonymous one, each component of a nested
definition) has a `NamespaceHead` (16 bytes):

| field | meaning |
|---|---|
| `namespace_kw` | the definition's `namespace` keyword (shared by the components of `a::b::c`) |
| `inline_kw` | the `inline` written on this opening: before `namespace`, or after the `::` before its component (`a::inline b`); invalid when none, also for an extension of an inline namespace that omits it; recorded for an extension that sema rejects for adding it to a non-inline namespace |
| `rbrace` | the closing `}` token consumed at the end of the definition's body (exact raw `Loc`, including digraph `%>` or a macro token; invalid when error recovery hit EOF without a `}`; WP-3875) |
| `flags` | `HAS_ATTRS`: the header holds an attribute-specifier (`[[...]]`, `__attribute__((...))`, `__declspec(...)`, `alignas(...)`), whether sema keeps, ignores or drops it (an unknown `[[foo]]`); `NOT_SPELLED`: a header token is not spelled where it stands, because it comes from a macro expansion (a name `NS` from `#define NS n`) or the file text between two header tokens holds more than whitespace, comments and line splices (a `_Pragma`, a macro that expands to nothing, a directive, an `#include`) |

The header is the tokens from the opening's `inline` or `namespace` to
its `{`, both included (a leading `export` and the declaration's other
leading tokens are not part of it). Each component's name is its row's
`name`, and its `{` is its row's `body.lo`. Locations are raw token
locations (§19.6): an `inline` or `namespace` from a macro (`#define INL
inline`, `#define NS namespace foo {`) is a macro location whose
`spelling_loc` is in the `#define` and whose `expansion_loc` is the use,
and a multi-file namespace (e.g. `namespace` in `b.h`, `other {` in `n1.h`,
`}` in `b.h`) keeps each token's exact raw `Loc` without ever repairing a
location into another file. The parser records the openings of a definition
together, before its body. It obtains `HAS_ATTRS` and `NOT_SPELLED` by looking
ahead from the header's first token to its `{` without consuming a token or
firing an event early. It records `rbrace` when closing the body.

WP-4533 also records `ATTRS_BEFORE_NAME` and `ATTRS_AFTER_NAME` in the
header flags. `ATTRS_BEFORE_NAME` records specifiers before the first name,
including on an unnamed namespace. `ATTRS_AFTER_NAME` records any tokens
consumed between the last name and the opening `{`. Both flags imply
`HAS_ATTRS`, including for empty specifiers or attributes that sema
drops. Clause extents, when enabled, give each parsed specifier's
raw token locations and declaration target (§27).

**Namespace-definition view (`NamespaceDef`, WP-3875).**
`DeclExtents::namespace_def(ast, d)` / `Ast::namespace_def(d)` (and the
`ExactSizeIterator` `DeclExtents::namespace_defs(ast)` /
`Ast::namespace_defs()`) return a `NamespaceDef` per namespace opening in
declaration order, assembled on demand from `ns_heads`, the opening's
`DeclExtent`, and `ast.decls.lexical_ctx(d)` (0 extra bytes stored):

| field | type | meaning |
|---|---|---|
| `decl` | `DeclId` | the `Namespace` declaration this opening built |
| `parent` | `DeclId` | lexical parent (`TranslationUnit`, enclosing `Namespace`, `LinkageSpec` for `extern "C++" {}`, `Export` for `export {}` / `export namespace`) |
| `namespace_kw` | `Loc` | raw `Loc` of `namespace` |
| `inline_kw` | `Option<Loc>` | raw `Loc` of `inline` written on this opening, if any |
| `name` | `Option<Span>` | raw name token span; explicitly `None` for an anonymous namespace |
| `lbrace` | `Loc` | raw `Loc` of `{` |
| `rbrace` | `Option<Loc>` | raw `Loc` of `}`; `None` only when EOF error recovery consumed no `}` |
| `component_index` | `u32` | 0-based index within a nested-namespace-definition (`0` when non-nested) |
| `component_count` | `u32` | component count of the nested-namespace-definition (`1` when non-nested) |
| `first_decl` | `DeclId` | first component's `DeclId` (`decl` when `component_index == 0`) |
| `has_attrs` | `bool` | `NamespaceHead::HAS_ATTRS` |
| `attrs_before_name` | `bool` | `NamespaceHead::ATTRS_BEFORE_NAME` |
| `attrs_after_name` | `bool` | `NamespaceHead::ATTRS_AFTER_NAME` |
| `not_spelled` | `bool` | `NamespaceHead::NOT_SPELLED` |

**Invariant** (checked by `DeclExtents::verify_namespace_defs(ast)`): when
`decl_extents` is on, every non-implicit `Namespace` declaration the parser
built has a `NamespaceDef` row — including macro-written definitions,
definitions inside `extern "C++" {}` or `export {}`, anonymous namespaces,
and multi-file definitions — and every `NamespaceDef` names a written
`Namespace` with valid `namespace_kw` and `lbrace`, matching name presence,
in-bounds `component_index < component_count`, consistent `first_decl`, and
`parent == lexical_ctx`. Off, `namespace_defs()` is empty and
`namespace_def(d)` is `None`. `-fsyntax-only` runs `verify_namespace_defs`
whenever `-fkiln-decl-extents` (or `-fkiln-dump-decl-extents`) is on, and
`cargo xtask extents` passes `-fkiln-decl-extents` and fails any unit whose
invariant check fails, so every unit of the corpus sweep verifies it.

Read access on `DeclExtents`: `namespace_head(d)` (opening `d`'s
header), `namespace_openings(d)` (the openings of `d`'s definition in
source order, `a`, `b`, `c` for any of them: the adjacent heads that
share the `namespace` keyword), `written_inline(d)` (and
`Ast::written_inline(d)`, `NamespaceHead::inline()`), `namespace_def(ast,
d)` / `Ast::namespace_def(d)`, `namespace_defs(ast)` /
`Ast::namespace_defs()`, `verify_namespace_defs(ast)`; `None` / empty when
`d` has no header or the table is off. Write: `set_namespace_head(d, h)`
and `set_namespace_rbrace(d, rbrace)`.

Storage: a side list `ns_heads` of `(DeclId, NamespaceHead)`, 20 bytes
per namespace opening (16 bytes for `NamespaceHead` + 4 for `DeclId`),
ascending by declaration; nothing in the row (whose three padding bytes
cannot hold a `Loc`), nothing per other declaration, and nothing when the
table is off: it is opt-in with the table. A namespace definition is never
parsed tentatively, so `truncate` leaves the list alone. On
`<bits/stdc++.h>` (libstdc++ 14, `-std=c++26`): 688 namespace openings,
27 with a written `inline`, 285 with an attribute in the header, 314 not
spelled (the library's namespace macros), 22 nested components, 38 inside
`LinkageSpec`; `ns_heads` holds 13,760 bytes live (688 × 20, +2,752 B over
WP-3850's 11,008 B; total `decl_extents` 4,581,916 B live and reserved);
off, the memory report has no `decl_extents` row (0 bytes allocated). The
dump (§19.7) appends ` ns=<L:C>` (` ns-exp=<L:C>` from a macro),
` inline=<L:C>` (` inline-exp=<L:C>` from a macro), ` rbrace=<L:C|none>`
(` rbrace-exp=<L:C>` from a macro), ` nested=<i>/<n>`
(when `component_count > 1`), ` parent=LinkageSpec|Export` (when lexically
inside a transparent `LinkageSpec` or `Export`), ` header-attrs`,
` attrs-before-name`, ` attrs-after-name` and ` header-unspelled` to a
namespace's row when their flags are set.

### 19.5 Declarator groups

`int a, *b = 0;` declares two variables that share `full` (`int a, *b =
0;`) and `specs_end` (after `int`; `prefix()` is `int`). Each `own` is its
init-declarator (`a`, `*b = 0`) and each `name` its identifier. A
class or enum defined in the group's decl-specifier-seq (`struct S {}
s, *p;`) has its own row first: `full` the declaration, `own` the
class-specifier. A structured binding declaration has the group row and
each binding a row whose `own` and `name` are its identifier (in a
condition or a for-range-declaration too). Fields,
bit-fields and member declarator lists are the same; a friend function
declaration gives the same row to the `Friend` and to the function it
declares. A friend declaration that names a class declared before it
(`friend struct P;`) or a member of another class (`friend void
H::h(G&);`, `friend B::~B();`) declares nothing new: the earlier
declaration keeps its row (WP-1932; the identifier-accounting test of
§18.8 found the overwrite); so does one naming a class template
specialization with a row (`friend struct Q<int>;` after `template <>
struct Q<int> {};`, WP-2470), and one naming an implicit specialization
or a member of one (`friend struct V<int>;`, `friend struct
O<char>::S;`) adds none (WP-2629). The `Friend` has its own row either
way.

### 19.6 Locations, speculation, PCH, modules

- **Raw `Loc`s.** Every bound is the location the lexer gave the token,
  so either end may lie in a macro expansion (`DECL(x)` gives a `full`
  starting in the macro body) and the two ends may be in different
  expansions; nothing is mapped to file ranges. A client maps them with
  the source manager (`spelling_loc`, `expansion_loc`) as diagnostics
  do. A `hi` is `lo + length` of the last token in its own location
  space.
- **Speculation.** The parser never re-parses consumed tokens (§18.5):
  a tentative scan records nothing, and late-parsed member bodies,
  default arguments and member initializers are captured tokens whose
  span is recorded when they are captured. `mark()`/`truncate(mark)`
  (dropping the later rows and their aliases) are there for any rollback
  and unit-tested.
- **PCH.** The table is written into snapshots (§17; FORMAT_VERSION
  129; 146 since WP-2091, which adds the module and import declarations'
  rows; 152 since WP-2470, which adds the later rows of §19.1; 157 since
  WP-2541, which adds the written attributes of §19.2; 213 since
  WP-3850, which adds the namespace headers of §19.4; 219 since WP-3875,
  which adds `NamespaceHead::rbrace`, `DeclExtents::imported_ranges`,
  `FileRangeError::{Imported, StaleFile}`, and `SourceManager::partial_bases`),
  with its on bit; the consumer then sets that bit from its own
  options. `DeclExtents`'s `Snap` codec preserves and validates
  `imported_ranges` (including checking each `Ok` `FileRange`'s `FileId`
  and byte range against the restored `SourceManager` via
  `DeclExtents::check_restored_files`); note that a PCH containing an
  `import` currently replays rather than snapshotting. `-fkiln-decl-extents`
  is part of the PCH identity (a producer and a consumer must agree);
  `-fkiln-dump-decl-extents` is not, and makes the producer take two passes.
- **Module images** (spec/modules.md §11.11; IMAGE_VERSION 62, 79
  since WP-2091, 81 since WP-2470, which carries every row of a
  declaration written more than once, 84 since WP-2541, which carries
  the rows' written attributes of §19.2, 117 since WP-3850, which
  carries the namespace openings' headers of §19.4, 121 since WP-3875,
  which adds `rbrace` to each namespace header entry and carries each
  extent row's pre-computed file-range verdict of §19.10, and 146 since
  WP-4533, which adds the namespace attribute placement flags). A
  module unit parsed with the
  table on carries a row
  per record that has one and per parameter of a function record,
  located in the image's location space; an importer whose table is on
  gives the declarations it builds the same rows (a template sharing its
  pattern's again). The declarations inside bodies are records once a
  carried body names them, so they have their rows too: the locals of an
  inline function, of an inline variable's initializer or of a
  template's pattern (instantiated in the importer or not), a
  declarator group's declarators, lambdas' parameters, init-captures
  and locals, block-scope classes and enumerations and their members,
  structured bindings, init-statements' and conditions' variables.
  A requires-expression's parameters, which are not records, are
  carried by their index among the image's requires-expression
  parameters (WP-2091). So a declaration reached through an imported
  definition has the row it has when the unit is parsed; only its
  `DeclId`, and so its place in the dump, differ. A body the image does
  not carry (a non-inline function's, which no importer reaches) has no
  rows in an importer built from the image, while replay parses it and
  records them. The module and import declarations (§19.9): an importer
  that replays the image's preamble (a partition, a unit with imports)
  preprocesses it and records their rows as replay does; an image
  without a preamble carries its module declaration's row, and the
  importer records it where it enters the unit. An extent location the
  image cannot carry fails the record (the image, for a
  requires-expression parameter or the module declaration) as any
  other location does. A unit replayed from source records its rows by
  parsing. The module cache key includes `decl-extents`.

### 19.7 The dump

`-fkiln-dump-decl-extents` prints, at the end of the TU, one line per
row (`iter()`): by declaration in `DeclId` order, a declaration written
more than once under one `DeclId` (§19.1) once per row in source order:

```
<Kind> '<name>'  full=<L:C>-<L:C> <;|}|-> [own=..] [name=<L:C>-<L:C> '<text>'] [qual=<L:C>] [body=..] [specs-end=<L:C>] [exp=<L:C>] [ns=<L:C> [ns-exp=<L:C>] [inline=<L:C> [inline-exp=<L:C>]] rbrace=<L:C|none> [rbrace-exp=<L:C>] [nested=<i>/<n>] [parent=LinkageSpec|Export] [header-attrs] [attrs-before-name] [attrs-after-name] [header-unspelled]]
```

Positions are spelling locations, prefixed with the file's base name and
`:` outside the main file. `own=` is printed when it differs from
`full`; `<text>` is the name's source text; `exp=` the expansion point of
a `full` that starts in a macro; `ns=` and the rest a namespace
opening's header (§19.4): its `namespace` keyword, the `inline` it
wrote and that one's expansion point when it comes from a macro, and
its two flags. A lambda in a qualified name prints as
`(lambda at <file>:L:C)` without directories. A module or import
declaration's row (§19.9) prints before the row of the first
declaration made after it (at the end when none is):

```
<ModuleDecl|ImportDecl|HeaderImportDecl> '<name>'  full=<L:C>-<L:C> <;|-> [export=.. '<text>'] keyword=.. '<text>' [name=.. '<text>'] [partition=.. '<text>'] [attrs=.. '<text>']
```

`<name>` is the source text from the module-name to the end of the
partition (`M.N:P`, `:P`, `<h>`). The harness directive
`decl-extents: <golden>` (spec/harness.md) compares the dump with a
golden file; `decl-extents: <golden> unordered` compares the two as
sorted lines, for an importer built from a module image, whose
`DeclId`s follow the image's record order rather than the parse's.

### 19.8 Cost

Measured with a release build on aarch64, `-fsyntax-only -std=c++26`
(WP-2090, remeasured by WP-2092 once the parse trims the table;
`-fkiln-memory-report` for the table and AST totals, "live" the bytes in
use and "reserved" the bytes held, peak RSS from the OS):

- *`<bits/stdc++.h>`* (libstdc++ 14): 89,294 declarations with a row
  (the rest of the arena's are implicit or instantiated). The table
  holds 4,557,124 bytes live: 51 bytes per row (44 for the row, the
  index's 4 per arena declaration spread over the rows), 27 per arena
  declaration; it reserved 6.40 MB before the trim and reserves exactly
  what it uses after it. Accounted memory grows from 42.95 MB to
  47.50 MB live (+10.6%), and from 63.19 MB to 67.75 MB reserved (69.59
  MB before the trim); peak RSS from about 92.0 MB to 96.5 MB (+4.9%);
  compile time is within noise (1.3-2.5 s either way on a loaded host).
- *A synthetic TU of 320,000 written declarations* (20,000 namespaces,
  each with a class of three fields and a method declaration, a
  function declaration of two parameters, a group of two variables, a
  typedef and an enumeration of three enumerators, one line per
  namespace): 320,000 rows, 15,360,300 bytes live (48 bytes per row);
  the table reserved 25.6 MB before the trim (vector doubling) and
  reserves 15.36 MB after it. Accounted memory grows from 26.18 MB to
  41.54 MB live (+59%: every declaration is written, there are no
  bodies or instantiations to dilute it), and from 41.43 MB to 56.79 MB
  reserved (67.03 MB before the trim); peak RSS from 53.9 MB to 70.0 MB
  (+30%), the same before and after the trim, which comes after the
  peak; compile time is within noise (0.4-0.6 s).
- *Off* (the default): the memory report is byte-identical to the build
  before the table (and to the build before WP-2091), peak RSS and
  compile time are within noise, module images are byte-identical but
  for the version word and the file's trailing hash, and the bench/oven
  counters are identical.

So the table stays opt-in: a tenth of the AST on a header-heavy TU and
more than half on one made only of written declarations is too much to
charge every compilation.

### 19.9 Module and import declarations (WP-2091)

A module-declaration ([module.unit]/1) and a module-import-declaration
([module.import]/1) are preprocessing directives ([cpp.module],
[cpp.import]) that make no declaration node: sema acts on them
(spec/modules.md §4) and nothing has a `DeclId` to key a row by. The
row shape of §19.2 does not fit them either: it has no field for the
keyword, the partition or the attributes, and its `own`, `qual`,
`body` and `specs_end` mean nothing for them. So they are a kind of row
of their own, `ModuleDeclExtent` (64 bytes, a `size_of` unit test),
kept in source order in `module_decls()`:

| field | type | meaning |
|---|---|---|
| `full` | `Span` | from `export`, or else the keyword, to the `;` |
| `export` | `Span` | `export`; invalid when not exported |
| `keyword` | `Span` | `module` or `import` |
| `name` | `Span` | the module-name with every dotted component (`a.b`), or the header-name of a header unit (`<h>`, `"h"`); invalid for `import :P;` |
| `partition` | `Span` | the module-partition, from its `:` to its last component |
| `attrs` | `Span` | the attribute-specifier-seq before the `;` (the tokens the preprocessor skips to it) |
| `semi` | `Span` | the `;`; invalid when it is missing (an error; `full` then ends at the last part) |
| `before` | `u32` | the index of the first declaration made after it, the dump's position (§19.7) |
| `kind` | `ModuleDeclKind` | `Module`, `Import` (a named module or a partition) or `HeaderImport` |

The preprocessor notes the parts' ranges while it reads the directive
(`kiln_pp::DirectiveParts` on the `ModuleDirective` event) whether the
table is on or not; the parser makes the row when it hands the event to
sema, so an `export import` (`export` set), the module declarations and
imports of every unit it reads (the imported units' and header units'
too) and the imports of a non-module unit all have rows. The global
module fragment's `module;` and the private module fragment's
`module :private;` are not module-declarations and have none, nor does
a directive the preprocessor rejected. Rows of a unit built from a
module image: §19.6.

### 19.10 Declaration file ranges (WP-3875)

Raw extent spans (§19.6) keep lexer token locations, which may lie inside
macro expansions or span included files. For tooling clients that need the
source-file bytes a declaration's text occupies, `DeclExtents::decl_file_range(d, sm)`
(forwarded as `Ast::decl_file_range(d, sm)`), `DeclExtents::decl_row_file_range(d, n, sm)`,
and `DeclExtents::span_file_range(span, sm)` compute `Result<FileRange, FileRangeError>`
directly from the recorded extent row and `SourceManager` (0 bytes of extra
storage on parsed TUs; rows imported from a module image carry their
pre-computed verdict in `DeclExtents::imported_ranges`):

- `FileRange { file: FileId, start: u32, end: u32 }` (12 bytes): the
  smallest contiguous byte range `[start, end)` in one `SourceManager`
  buffer (`file`) that contains every recorded token/span of the
  declaration (`full`, `own`, `name`, `qual`, `body`, `specs_end`, any
  `NamespaceHead` keywords/`}`, and any `WrittenAttr` spans). Byte offsets
  are relative to `sm.text(file)` (helper `FileRange::text(sm)` slices it).
  For lazily-loaded or recorded module/snapshot files, returning `Ok`
  requires that `SourceManager::file_matches_disk(file)` succeed:
  - **Path-identity rule.** The path resolved by the importer from the
    buffer's name (`sm.work_dir().join(sm.file_name(file))`) and the
    exporter's verified absolute disk path (`ImageFile::path` for
    declaration-image files, `CapsuleFile::disk_path` for replayed module
    files) must both refer to the same regular on-disk file through equal
    canonical paths or an unambiguous hard-link identity. Both paths
    must reach disk content without overlay replacement or removal.
    If the importer runs in another working directory where an
    exporter-relative buffer name (`p.cppm`, `./h.h`) does not resolve to
    the exporter's verified file — including when a decoy or byte-identical
    copy exists at the importer-relative path — `file_matches_disk` fails
    closed and returns `Err(FileRangeError::StaleFile)`.
  - **Content check.** The verified on-disk file's decoded UTF-8 bytes must
    still match the buffer's recorded byte length and **64-bit FNV-1a**
    content hash (`kiln_source::hash::content_hash`, not cryptographic).
  - **Caching and non-rechecked origins.** Disk verification (both
    path-identity and 64-bit FNV-1a content check) runs **once per buffer
    per process** and is cached via `OnceLock`. Normal `Disk`, `Virtual`,
    and `Overlay` buffers are not re-checked against the filesystem, so a
    long-lived client holding a `SourceManager` can still observe `Ok`
    after a subsequent on-disk edit.
  A stale, missing, path-mismatched, or stand-in recorded copy returns
  `Err(FileRangeError::StaleFile)`.
- **Macro invocations included.** Every macro-expanded token walks outward
  through `SourceManager::expansion_info` to its outermost invocation in
  one file, including the entire invocation: macro name through closing `)`
  for function-like macros (including multi-line invocations and tokens
  coming from macro arguments or nested macro expansions), or macro name
  for object-like macros. Unlike `SourceManager::editable_file_range`
  (spec/source.md "Editable file ranges"), which refuses a declaration that
  does not begin and end on macro-expansion boundaries (e.g. one of two
  declarations produced by a single macro), `decl_file_range` includes the
  whole enclosing invocation.
- **Never approximate.** When no single contiguous file range exists, the
  query returns an explicit `Err(FileRangeError)` rather than a partial or
  repaired range. Beyond checking every recorded span endpoint, both
  `decl_row_file_range` and `span_file_range` check the interior of the
  candidate file range `[start, end)` against `SourceManager`'s lazily
  indexed `#include`/`#embed` sites and cross-file macro invocation
  endpoints (`SourceManager::has_inclusion_or_embed_in`,
  `SourceManager::has_cross_file_macro_in`, O(log N) per query after one
  linear scan). The interior check is conservative: any recorded inclusion
  inside `[start, end)` — including a zero-token `#include` that actually
  entered the file — returns `Err(FileRangeError::SpansFiles)`, whereas a
  skipped re-include (include guard or `#pragma once`) records no inclusion
  and gives `Ok`, as do normal single-file macro invocations inside
  `[start, end)` and directives outside `[start, end)`.
  - `FileRangeError::NoExtent`: `d` has no recorded extent row (recording
    is off, or `d` is implicit or an instantiation).
  - `FileRangeError::SpansFiles`: the declaration's tokens (after macro
    expansion) lie in more than one file or more than one `#include`
    inclusion of a file (including a multi-file namespace whose `namespace`
    and `}` lie in one header while its name and `{` lie in an included
    header), or an `#include`/`#include_next`/`#import` or `#embed`
    directive occurs inside `[start, end)` (or a span endpoint comes from
    `#embed`).
  - `FileRangeError::MacroSpansFiles`: a macro invocation contributing a
    token — or any cross-file macro invocation starting in `[start, end)`
    or ending in `(start, end]` — has its outermost start and end in
    different files or inclusions (e.g. `F(` at the end of a header closed
    by `3)` in the includer).
  - `FileRangeError::Synthetic`: a token has no real file location
    (invalid, unknown, or expanded directly inside `<built-in>`,
    `<command line>`, or `<scratch space>`).
  - `FileRangeError::Imported`: `span_file_range` (or a recomputation on a
    row without a stored verdict) touched a file range or macro expansion
    entry recreated from a partial module-image location table
    (`SourceManager::is_partial_entry`), where uncarried interior
    `#include`/`#embed`/cross-file macro records are absent. Use
    `decl_file_range` / `decl_row_file_range` to query an imported
    declaration's stored verdict.
  - `FileRangeError::StaleFile`: the target `SourceManager` buffer comes
    from a lazily-loaded or recorded module/snapshot file whose on-disk
    bytes no longer match the buffer's recorded length and 64-bit FNV-1a
    hash (modified — including same-length edits — or missing), whose
    importer-resolved buffer name (`sm.work_dir().join(sm.file_name(file))`)
    does not identify the same on-disk file (`FileKey`) as the exporter's
    verified absolute path, or which is a recorded fallback stand-in copy.
- **Module images (`-fkiln-bmi-image`).** A module image carries only
  source-manager records referenced by carried locations, so an interior
  `#include`, `#embed`, or cross-file macro whose tokens are not carried
  (e.g. a `static_assert` inside an included header) leaves no inclusion or
  expansion record in the importer's `SourceManager`. `Locs::build_rooted`
  marks every recreated file range and macro expansion base in
  `SourceManager::partial_bases`, so `span_file_range` on any imported span
  fails closed with `Err(FileRangeError::Imported)`. To ensure an imported
  declaration never falsely returns `Ok`, the image writer evaluates
  `decl_row_file_range` against the exporting unit's complete
  `SourceManager` and stores each carried row's `Result<FileRange, FileRangeError>`
  verdict in the `extents` section (a 1-byte `OkSameAsFull` tag when `Ok`
  matches the row's carried raw `full` span, an explicit `Ok` file-table
  index + byte range otherwise, or a 1-byte `FileRangeError` tag). On
  import, `DeclExtents::imported_ranges` stores the remapped verdict per
  imported row, and `decl_row_file_range` / `decl_file_range` return it
  directly (after verifying `SourceManager::file_matches_disk` for `Ok`
  verdicts) without recomputing from partial import-side records
  (preserving exact verdicts across transitive module images; mutating a
  row via `set`, `get_mut`, `entry`, `add_attr`, `set_namespace_head`, or
  `set_namespace_rbrace` clears its stored verdict).

Tests: `crates/kiln_source/src/manager.rs`
(`range_boundary_queries_cover_inclusions_embeds_and_cross_file_macros`,
`file_matches_disk_enforces_path_identity_against_work_dir`),
`crates/kiln_ast/src/decl_extents.rs` (row sizes, off records
nothing, set and share, `semi`/`prefix`, truncation, lambda names,
module rows only when on, the trimmed capacity;
`namespace_heads_group_by_definition`, WP-3850/WP-3875;
`imported_file_ranges_preserve_verdicts_and_rollback`,
`mutating_imported_row_clears_stored_verdict`,
`imported_range_snapshot_round_trip_and_file_bounds`, WP-3875),
`crates/kiln_sema/src/bmi_image.rs`
(`extent_verdicts_compact_encoding_and_validation`, `fuzz_never_panics`),
`crates/kiln_sema/src/snap.rs`
(`get_ast_checks_imported_file_range_bounds`),
`crates/kiln_parse/tests/decl_extents.rs` (the API on parsed source,
capacity equal to length after the parse; `every_written_declaration_has_a_row`:
every declaration of a source of every kind has a row but implicit
declarations and copies, no instantiation has one, and
`verify_namespace_defs` passes; `written_inline_is_per_opening` and
`namespace_header_shape`, WP-3850; `namespace_defs_multifile_repro`,
`namespace_defs_all_forms_and_parents`, `decl_file_range_macros`,
`decl_file_range_errors`, `decl_file_range_interior_directives_and_macros`,
and `namespace_unclosed_eof_dumps_rbrace_none`, WP-3875),
`crates/kiln_driver/src/snap_tests.rs` (`snapshot_round_trip_decl_extents`,
verifying `namespace_defs()` round-trip and invariant),
`crates/kiln_driver/tests/modules_bmi.rs`
(`image_decl_file_range_preserves_interior_errors_and_ok_controls`,
`image_span_file_range_rejects_partial_records`,
`stale_module_files_do_not_return_ok_file_ranges`,
`image_cross_dir_decoy_buffers_do_not_return_ok_file_ranges`,
`replay_cross_dir_identical_copy_does_not_return_ok_file_ranges`,
verifying exact `decl_file_range` agreement, `span_file_range` fail-closed
`Imported` rejection, path-identity enforcement across working directories,
and `StaleFile` detection across module compilation,
`-fkiln-bmi-image`, replay, and transitive module re-exports, WP-3875)
and `tests/conformance/decl_extents/` (one per case of §19.2-§19.6,
macros, templates, a PCH and module-image round trips:
`module-image.cpp`/`module-replay.cpp` for an image without a preamble,
`module-bodies-image.cpp`/`module-bodies-replay.cpp` for the
declarations inside bodies, a partition, attributes, `export import`
and a header unit; `elaborated-refs.cpp`, `stmt-decls.cpp` and
`contract-result.cpp` for WP-2629/WP-2630; `written-inline.cpp`,
`written-inline-mismatch.cpp` and `namespace-header.cpp` for the
namespace headers of §19.4, which `namespaces.cpp`, `pch.cpp` and the
module pair also carry, WP-3850; `ns-split-a.cpp`, `ns-split-c.cpp`, and
`ns-unclosed-eof.cpp` for multi-file and EOF-unclosed namespace
definitions, WP-3875).

## 20. Public tables for tooling clients (WP-2024)

Tooling clients that read the `Ast` directly (indexers, refactoring
tools, digesters) meet nodes whose words are untyped `u32`s. This
section lists the tables that say what each word holds, and the
promise that comes with them.

### 20.1 The operand-role table (`kiln_ast::roles`)

- `Role` names what a word holds: `Zero` (always 0), an id of an arena
  (`Expr`, `Stmt`, `Decl`, `Attr`, `TypeId`, `Profile`, `Nns`,
  `ArgList`, `TemplateName`, `Symbol`, `DeclName`, `StringLit`,
  `ConstValue`, `Reflection`, `Lambda`, `Annotation`), a `QualType`
  (`Type`), a raw `Loc`, a builtin id, `Opt(r)` (0 or an `r`),
  `List(r)` (a `ListId` of `r`s), a side-table index (`Side`) or record
  (`Record`), an enum value at most `max` (`Enum`), a `Bool`, a plain
  number (`Value`), `Bits(fields)` (named bit fields, each with its own
  role) and `Cond { when, then, otherwise }`, a role that depends on a
  flag bit, on `aux` (a bit or a value) or on the value of the node's
  `a` or `b` word (a marker such as an unchecked `visibility`'s
  `u32::MAX`). `Role::resolve(Words)` picks the branch for a node from
  its flags, `aux`, `a` and `b`; `Words::CHECKED_ATTR` is an
  attribute's final form, the one the module image carries.
- One row per kind: `TYPE_ROLES` (a `TypeNode`'s `aux` and `data`, and
  the words of its pair or triple payload, which
  `TypeContext::payload_words` returns), `EXPR_ROLES` (`a`, `b`, `aux`
  and the per-kind flag bits 4–7 of `ExprNode::raw_bits`),
  `STMT_ROLES` (`a`, `b`, `aux`), `ATTR_ROLES` (`a`, `b` and the
  per-kind flags, sorted by `AttrKind`; `ATTR_FLAGS` are the flags every
  attribute shares) and `COLD_MAPS` (every side map keyed by a node id:
  its owner, name, key and value). The lookups are `type_roles`,
  `expr_roles`, `stmt_roles` and `attr_roles`.
- On index-taking allocation attributes, `format`, and `nonnull`, bit 5
  (`WRITTEN_PARAMETER_INDICES`) marks operands still in their written form.
  Normalizing the operands consumes the bit. A checked attribute whose
  operands have been converted to parameter indices has the bit clear
  (WP-4550).
  With the bit set, `malloc` stores the deallocator and optional index
  as expression words in `a` and `b`. Its checked operands are both
  zero. `format` stores the two written index expression words in a
  list in `b`, then packs the checked one-based indices as
  `F | A << 16`. A missing expression in a written operand is encoded
  as zero. Rejected nodes may retain their written operands in the
  attribute arena (WP-4558).
- The module-image writer and reader derive their per-attribute word
  checks from `ATTR_ROLES` (`bmi_image::attrs::op_of`), so the image and
  the table cannot drift; a golden copy of the earlier hand-written
  table pins the image format.
- Tests: `kiln_ast::roles` (a row for every kind, every cold map, enum
  maxima equal to the enums, non-overlapping fields),
  `kiln_sema::bmi_image` (the image accepts no word outside its role)
  and `crates/kiln_parse/tests/operand_roles.rs` (every word of a real
  AST fits its row; `KILN_ROLES_DIR` runs it over a directory).

#### Expression flag roles (WP-4544)

`ExprRoles::flag_roles` provides three disjoint masks for `ExprNode::raw_bits`.
Bits 0–3 hold the value category and object kind and are semantic for every
kind. Unassigned per-kind bits are reserved. The masks classify these flags.

| Expression kind | Semantic | Spelling and provenance | Conditional ABI |
| --- | --- | --- | --- |
| `IntegerLiteral` | `WIDE` | | |
| `DeclRefExpr` | `NAMES_CLOSURE_COPY`, `REFERS_TO_ENCLOSING`, `IMMEDIATE_ESCALATING` | `HAD_MULTIPLE_CANDIDATES` | |
| `MemberExpr` | `ARROW`, `SPLICED` | `HAD_MULTIPLE_CANDIDATES` | |
| `SubstNonTypeTemplateParmExpr` | `REFERENCE_PARAMETER` | | |
| `UnaryOperator` | `CANNOT_OVERFLOW` | | |
| `CallExpr` | `ASSUME_IGNORED` | `MEMBER_SYNTAX`, `ADL` | `DEPENDENT_CALLEE_LOOKUP` |
| `CXXOperatorCallExpr` | | `ADL` | |
| `ImplicitCastExpr` | `PART_OF_EXPLICIT_CAST` | | |
| `InitListExpr` | | | `DESIGNATED` |
| `CXXConstructExpr`, `CXXTemporaryObjectExpr` | | `HAD_MULTIPLE_CANDIDATES` | |
| `CXXNewExpr` | `GLOBAL`, `ARRAY_FORM`, `PASS_ALIGN` | | |
| `CXXDeleteExpr` | `GLOBAL`, `ARRAY_FORM`, `ARRAY_AS_WRITTEN` | | |
| `CXXTypeidExpr`, `UnaryExprOrTypeTraitExpr`, `GenericSelectionExpr` | `ARG_IS_TYPE` | | |
| `ExtVectorElementExpr` | `ARROW` | | |

A semantic digest can mask the header with `semantic` and account for source
spelling and lookup provenance through the written-reference evidence. It
incorporates conditional ABI evidence through the corresponding ABI accessor.
For `DEPENDENT_CALLEE_LOOKUP`, use
`kiln_abi::call_spelling_uses_dependent_lookup` or
`kiln_abi::call_spelling_uses_dependent_lookup_in` with the encoding context
(`CallSpellingContext::Owner`, `NonSignature`, or `Unknown`) and Clang
compatibility (spec/abi.md §8.16, WP-4703). Recorded non-signature contexts
(a context whose innermost holder contributes no signature bytes) and
non-signature declarations (such as class- or namespace-scope `static_assert`
and non-template variable initializers) return `false`; signature owners
run the mangler's exact decision; an unknown owner keeps potentially
significant spelling evidence. For the paired semantic check — whether
qualifying a `CallExpr` could change its candidate set through ADL at
definition or instantiation — use `kiln_abi::call_spelling_is_adl_open`
(spec/abi.md §8.16), passing the template-definition (pattern) `CallExpr`
to evaluate a source spelling across all instantiations (an instantiated
`CallExpr` answers for that single instantiation only). It answers `false`
only when ADL is already off by exact AST evidence or when no written
argument is type-dependent (nor an unexpanded pack, braced initializer list,
overload set, function or member-function template-id, or error) and no
written argument type has associated namespaces, classes, or enumerations. `DESIGNATED` marks a semantic sublist
opened by a designator without braces. When encoding a dependent
expression, the ABI traversal takes the designators and explicit braces
from the associated syntactic list (spec/abi.md §8.15, WP-4552).
`DESIGNATED` has no ABI accessor: a hash that includes
`syntactic_list` may omit it; otherwise it must always be hashed.
The operand roles for `a`, `b` and `aux` continue to describe how to
read those fields.

### 20.2 Descriptors of the borrowed views

`TypeView`, `ArgView`, `ParamAbi`, `AddrSpace`, `ConstValue`, `Scalar`,
`ByteImage` and `DeclNameView` derive `kiln_snap::Describe`: a
descriptor text (variants with their discriminants, fields with their
types, as `Snap` writes it, spec/snap.md) that a client checks to know
it reads the same layout. The derive adds nothing to the snapshot
schema. `crates/kiln_ast/src/view_descriptors.txt` is the golden of the
eight descriptors (test `roles::tests::view_descriptors_are_pinned`).

### 20.3 Stable names

- `FuncInfo`'s layout constants (`VARIADIC`, `REF_SHIFT`,
  `QUALS_SHIFT`, `CC_SHIFT`, `NORETURN`, `TRAILING`, `NO_CSR`,
  `REGPARM_SHIFT`, `SME_SHIFT`), with `sme::FLAGS` and `sme::STATES`
  naming the SME bits.
- `fp_bit::ALL`: the floating-point option bits by name.
- `AddrSpace::NAMED`: the address-space words by name.
- `decl::atomic::ALL`: every atomic builtin id, sorted (ids 1..=38 are
  the operations).

### 20.4 Expression profiles

A `DependentDecltype`, a dependent array bound and a dependent
`noexcept` compare by the canonical profile of their expression
(spec/types.md §7.2). `Ast::expr_profile_words(e)` returns its word
sequence, the one `TypeContext::profile` interns. A typed walk of
those words (which of them are canonical type, nested-name-specifier,
argument-list, template-name and declaration ids) is not public yet.

### 20.5 Printed names: diagnostic, dump, key (WP-2477, WP-2545, WP-3881)

A client that keys anything on a printed type name uses the key printer,
`kiln_ast::dump::AstNames::for_keys(ast, sources).type_key(q)` (and
`decl_key(d)` for declarations): two different types or template-argument
values never print alike there (with lossless floating-point values
including canonicalized x87 80-bit `long double` encodings, and
`.<anon N> = ...` union members where `N` is the 0-based index in the
record's field list, counting unnamed bit-fields even though
`[class.bit]/2` notes they are not members, so indices cannot collide).
Written-reference dumps (`WrittenRefs::dump`), declaration-extent dumps
(`DeclExtents::dump`), and function-name dump labels and sort keys
(`FnNames::dump`, `FnNames::iter`, while keeping the printed
`__PRETTY_FUNCTION__` bytes in clang form) also enable `exact_floats`. The
diagnostic printer (`DiagNames`, clang's text) and the default dump
printer (`AstNames`, AST/vtable dumps, and `AstNames::for_debug_info`)
follow clang, which prints, for example, `S<(int *)nullptr>` and
`S<(char *)nullptr>` both as `S<nullptr>`, `1.0` and `1.0f` both as
`1.000000e+00`, and a `Local` class of `f()` and one of `g()` both as
`Local`. spec/types.md §12.1 states which printer prints what.

`AstNames::write_component(d, out)` (WP-3881) is public for tooling
clients that assemble qualified names component by component: it appends
only declaration `d`'s own component (its unqualified name via
`write_name`, or for unnamed declarations its typedef-for-linkage name,
`(anonymous namespace)`, `(lambda)` under `closure_as_lambda`,
`(unnamed <tag>)` under `local_scopes`, `(anonymous <tag>)`, or
`(anonymous enum)`; nothing for unnamed parameters/fields), without any
enclosing scope qualifiers, template argument lists, function parameters,
source locations, or local-entity ordinals.

### 20.6 Stability

Every value in these tables (a row's roles, an enum maximum, a field's
bits, a named constant, a descriptor) is stable within a snapshot
`FORMAT_VERSION`: a change to any of them is a format bump, and the
tests above fail on one that is not.

## 21. Written extents of expressions (WP-2327)

A tooling client that moves, wraps or replaces an expression as text
needs its first and last token exactly; a range one token short (clang's
`getEndLoc` falling back to the node's own location) breaks the edit.
This section is the promise kiln makes, and where it makes none.

### 21.1 The guarantee

- `kiln_ast::expr_extent::WrittenExtents::new(ast)` is the tree's view
  and its `get(e) -> Option<(Loc, Loc)>` the location of the first and
  of the last token of `e` as written, on the finished tree, or `None`.
  A `Some` is exact for every kind: there is no fallback to the node's
  own location. The two locations are token starts and may be macro
  locations. `new` makes one pass over the lambdas, the expressions, and
  the statements (to find the nodes of 21.2 with nothing written: capture
  initializers, the names unwritten calls call by, synthesized array
  bounds, synthesized `0` operands of rewritten `<=>` comparisons, and
  compiler-synthesized expansion-statement expressions, plus the
  semantic-form operators of `CXXRewrittenBinaryOperator`s), keeping them
  in hash sets/maps: per node of the tree a one-word kind test at view
  time, and a set/map entry only for a node found. An
  expression extent never covers declaration specifiers: for a
  variable's declaration range (such as `int e` in `for (int e : v)`),
  read its `VarDecl`'s `DeclExtent.full` from the declaration-extent
  table (§19.2).
- **Complexity and memoisation (WP-3770)**: an all-nodes extent pass
  through one `WrittenExtents` (or `ExprExtents`) view is O(n) total
  across left-deep, right-deep, conditional, member-call,
  `MEMBER_SYNTAX`, overloaded-operator, and brace-elided initializer
  chains. `WrittenExtents` owns a lazily allocated `RefCell<ExtentMemo>`
  with three per-`ExprId` dense value/distance pairs (`first` +
  `first_dist`, `last` + `last_dist`, `written` + `written_dist`) and a
  shared `state: Vec<u8>` known-bit table, filled bottom-up along each
  walked spine so every node on a spine is answered by one walk and
  every subsequent query on that spine is O(1). Wrapper unwrapping
  (`written_node`) and operand spines (`written_first` / `written_last`)
  keep their separate `MAX_STEPS` (`2^20`) budgets; a cutoff records
  only the queried root as `None` (never poisoning closer nodes along
  the path), and memo hits check the cached step distance against the
  budget so pre-order, reverse-order, and unmemoised walks agree
  identically even past the limit. Each direction allocates its table
  only when a walk in that direction exceeds `MEMO_SHALLOW` (8) steps:
  - **Zero cost when unused or shallow**: `Ast` carries no memo field
    (0 bytes and 0 work during parsing, sema, or codegen; no PCH or
    module-image change), `WrittenExtents::new` allocates 0 memo bytes,
    and single shallow queries or trees with no spine deeper than 8
    steps allocate 0 memo bytes.
  - **Memory cost when spilled**: 1 byte/`ExprId` (`state`) plus
    8 bytes/`ExprId` (4 B value + 4 B step distance) per spilled
    direction — 9 bytes/`ExprId` if only one direction spills,
    17 bytes/`ExprId` when both `first` and `last` spill, and at most
    25 bytes/`ExprId` if `written_node` also spills (on
    `<bits/stdc++.h>`, 390,917 expressions: 0 B without extents,
    6.34 MiB for `first` + `last`, at most 9.32 MiB if all three spill).
  - **Interior-mutability trade-off**: placing `RefCell<ExtentMemo>` in
    the view rather than in `Ast` preserves `&Ast` and keeps `Ast`
    `Send + Sync` with zero default-compile overhead; `WrittenExtents`
    (and `ExprExtents` / `StmtExtents`) remain `Send` and become `!Sync`
    (each thread builds its own view over `&Ast`). `kiln_lex::token_end`
    also disables the lexer's to-EOF phase-2 dirty scan
    (`skip_phase2_scan`), so client byte-range dumps (`ExprExtents::dump`,
    `-fkiln-dump-expr-extents`) stay O(n) in file length too.
- `kiln_parse::ExprExtents::new(ast, sm, interner, lex_options)` is the
  client's view: its `written_extent(e)` is `WrittenExtents::get` when
  the pair is one file range by the rule of spec/lex.md "Token ranges"
  (and not a scratch buffer), else `None`, so a `Some` is always
  expressible; `written_range(e) -> Option<(FileId, u32, u32)>` is that
  range in bytes, end exclusive.
- Nothing is computed while parsing: the walk reads what the tree already
  holds (operands, `ExprArena::end_loc` and its cold side table of
  closing tokens, the qualified-name begins of `templates.expr_begin`).
  No node grew and no stored location was added; one per-kind flag bit
  (`ExprFlags::DESIGNATED` on `InitListExpr`, 21.2) is new, carried in
  the node's bits as every flag is, so the module image and the PCH
  snapshot keep their layout (no format bump). Sema records a few more
  closing tokens and qualifier begins in the tables it already has (the
  `>` of a member template-id and of a resolved function template-id,
  the `::` of a qualified builtin, the `)` of `__builtin_bit_cast` and
  `__builtin_choose_expr`), which clang's `getBeginLoc` / `getEndLoc`
  give too, and a member call whose object it converts
  keeps the `__extension__`, `__builtin_choose_expr` or `_Generic`
  around its callee, as clang converts the object in place (before,
  only parentheses were kept, and the call began at the member).
- WP-2350..WP-2353 record more in the same two cold maps (the
  `end_loc` side table and `templates.expr_begin`), only where the
  location is not the node's own: the last token of an id-expression or
  member designator that is not one token (an operator- or
  conversion-function-id, a dependent template-id's `>`, a
  pseudo-destructor's destroyed type, always), recorded by the parser
  after the name (`Sema::keep_name_extent`) and kept on the reference or
  member access the call resolves it to; the qualifier begin of a member
  access through an implicit `this` and of a qualified concept-id; the
  `.` or `[` a `DesignatedInitExpr` begins with; and the `(` or the cast
  a `CXXParenListInitExpr` begins with (`Sema::keep_paren_list_begin`).
  Sema's `init::Designator::Field` keeps its `.`, which changes the PCH
  snapshot schema (no node or image change).
- WP-2460..WP-2464 close the shapes WP-2350 left, in the same two maps
  (no node, image or snapshot change): a `CXXDependentScopeMemberExpr`
  with no object is an implicit `this->name` (a dependent
  conversion-function-id `operator T*()`, a member named by a dependent
  using-declarator), begun at its name or recorded qualifier and ended
  at its recorded last token; the overload set `&B::f` is turned into
  (`member_overload_as_lookup`) and the pointer to member it resolves to
  keep the qualifier's begin, as does a reference to a static member
  template's specialization through an implicit `this` (`s<0>`,
  `B::s<1>`); an array `new`'s parenthesized aggregate initialization
  keeps its `(`; and `&this->sf<int>`, resolved to the specialization,
  keeps the template-id's `>`.
- WP-2721..WP-2724, in the same maps and in one aux bit the node kind
  already has (no node or image change; the PCH snapshot schema names
  one more transient sema field, `direct_list_entity`, so
  `FORMAT_VERSION` is 184): `Ast::begin_loc`
  begins a qualified member access through an implicit `this`
  (`Q::f(2)` calling a non-static member of an overload set,
  `Q::t<int>(4)`) at the qualifier, as the client view already did; a
  constructor called for a braced list ends at its `}`; the copy a
  list's single element of the class makes ([dcl.init.list]/3.2) is
  that list's construction (`ExprArena::set_construct_list_braces`);
  and a member variable template's template arguments are recorded
  outside a template too, so `d.twice<7>` ends at its `>` from them.
- WP-2828 checked, and pins (`a_specifier_begins_the_name_it_qualifies`
  in `crates/kiln_parse/tests/expr_extents.rs`), that a name qualified
  by a `decltype(...)::` or splice specifier begins at the specifier's
  first token, as clang's `getBeginLoc` (19 and 22) begins
  `decltype(s)::m` at the `decltype`: `decltype(s)::N::k`,
  `&decltype(s)::f`, the dependent `decltype(t)::m`, `[:^^S:]::m` (the
  `[:`) and `template [:^^X:]<int>::v` (the `template`). The begin is
  the qualifier begin sema already records (`templates.expr_begin`, from
  the parser's `nns_start`); nothing changed. The written-reference
  entry of such a name now reaches the same token (§18.11.2).
- WP-3691 sets one per-kind flag bit (`ExprFlags::MEMBER_SYNTAX`, bit 4
  on `CallExpr`, clang's `CallExpr::usesMemberSyntax()`; carried in the
  node's existing flag byte, no PCH or image layout change) when sema
  builds a `CallExpr` for a C++23 explicit-object member function written
  with member syntax (`s.f(2)`, `(*p).f(2)`, `p->f(2)`, `this->f(2)`,
  implicit-object `f(2)` inside a member, and template instantiations of
  `t.f(2)`). `WrittenExtents::written_first` and `Ast::begin_loc` begin
  such calls at argument 0 (the object), while non-member calls such as
  `(&S::f)(s, 2)` keep their callee begin and explicit-object `operator()`
  (`CXXOperatorCallExpr`) already begins at its object.

### 21.2 Decisions

- **Implicit wrappers** (`ImplicitCastExpr`, `MaterializeTemporaryExpr`,
  `CXXBindTemporaryExpr`, `ExprWithCleanups`, `ConstantExpr`,
  `CXXStdInitializerListExpr`) have the extent of the written node
  inside them.
- **Nothing written**: `CXXDefaultArgExpr`, `CXXDefaultInitExpr`,
  `ImplicitValueInitExpr`, `NoInitExpr`, `ArrayInitLoopExpr`,
  `ArrayInitIndexExpr`, `OpaqueValueExpr`, `CXXExpansionSelectExpr`, an
  implicit `CoawaitExpr` (an initial or final suspend point), an implicit
  `CXXThisExpr` (also the object of `X::~X()` in a member function), the
  initializer of an implicit lambda capture and of a variable length
  array bound's capture, a reference to an implicitly declared variable
  (a coroutine's promise, a range-`for`'s range), a member access whose
  object the compiler made (an awaiter), a call with no written parentheses
  that is not a user-defined literal, the name such a call calls by (a
  coroutine's `from_address`), an array bound `new` takes from an array
  typedef or completes from the initializer (`new int[]{1, 2}`), the
  synthesized `0` operand (and any implicit conversion or constructor
  wrapper around it) of a `<=>`-rewritten comparison, and the
  compiler-synthesized expressions of an expanded `CXXExpansionStmt` are
  `None`.
- **Calls without parentheses**: a user-defined literal (`12_k`,
  `"ab" "cd"_sv`) is its literal, through the last piece of a
  concatenation; an implicit conversion function call (`int i = s;`)
  is its object. `Ast::begin_loc` and `Ast::end_loc` agree (WP-2543,
  clang `UserDefinedLiteral::getBeginLoc`/`getEndLoc`, the same in
  clang 19 and 22): the call (`Ast::is_udl_call`) begins at the literal
  token's start, not at its callee, so an expression it begins
  (`12_k + 1`) begins there too; it ends at the literal, a concatenated
  string at its last piece. The callee (`DeclRefExpr` of
  `operator""_k`) keeps its own location, the ud-suffix, as clang's.
- **Split `>`** (WP-2542): a template-id closed by the first `>` of a
  `>>`, `>=` or `>>=` ([temp.names]/4; `>>>` lexes as `>>` then `>`)
  ends at that one character. The parser records each such `>` (the
  first character, and the second of a `>>` whose rest is a `>`) in
  `Ast::split_greaters`, the set sema's `token_end` reads; the client
  extents measure their last token with `kiln_lex::token_range_split`
  over it (spec/lex.md "End of a token"). The set is part of the AST's
  PCH snapshot and of a module image (spec/modules.md §11.11, `splits`
  section), so a unit built from either measures the same ends.
- **Brace elision**: a list whose braces were elided begins at its first
  written initializer and ends at its last; one a designator opens
  (`.a.y = 3`'s list of `a`) begins inside the designator, at a part
  the tree does not keep, and is `None` (`ExprFlags::DESIGNATED`).
- **Designated clauses** (a `DesignatedInitExpr`, kept in a dependent
  list): from the first designator's `.` or `[` (a GNU `name:`'s name)
  to the initializer's last token.
- **Parenthesized aggregate initialization** (`CXXParenListInitExpr`):
  from its `(` (`S s(1, 2)`, `S(1, 2)`, `new S(1, 2)`, `m(1, 2)` in a
  mem-initializer) or, made by a cast, from the cast's first token
  (`static_cast<S>(1)`, `(S)1`), as clang's `getBeginLoc`, to its stored
  end (the `)`; a C-style cast's operand); an array `new`'s
  (`new int[2](1, 2)`, `new int[](1, 2, 3)`, `new R[2][2]({R(4)})`) from
  its `(`. One whose begin was not recorded is `None`.
- **List construction** (WP-2723, clang's `CXXConstructExpr ... list`):
  a constructor called for a braced list (`N m{1}`, `h({1})`, the copy
  `{x}` of `g({x})` for a parameter of `x`'s class or a base of it)
  begins at a direct-list-initialized variable's name or, for a
  copy-list-initialization and an argument, at the `{`, and ends at
  the `}`; in a `T{x}` temporary the copy begins at `T`, as clang's
  `CXXTemporaryObjectExpr`. A `T{...}` keeps its own end. Not yet
  clang's: a reference bound directly to a list's single element
  (`f({x})` for `const O&`) and a prvalue element of the class
  (`g({O{x}})`), where clang keeps a transparent `InitListExpr` around
  the element and kiln has the element only, so the argument is `x`
  (resp. `O{x}`), not `{x}`.
- **Substituted template arguments**: a `SubstNonTypeTemplateParmExpr`
  (the value of a non-type template argument in an instantiated
  member's initializer) is the one token of the parameter's name it
  replaces.
- **Instantiated expressions** (WP-3704): on a specialization's body,
  `WrittenExtents::get` and `ExprExtents::written_extent` map every node
  back to the template pattern's written tokens by the following rule:
  - *Shared non-dependent nodes*: when substitution does not need to
    rebuild an expression (apart from the three rebuilt/copied
    exceptions: a non-dependent overloaded member access whose overload
    set resolution consumes, a node dealiased in an expansion, and a
    lifetime-extended temporary copied by `unshare_temporaries` together
    with its `end_loc` and `templates.expr_begin`), the specialization
    holds the pattern's own `ExprId`, so its extent is the pattern's.
  - *Rebuilt nodes*: a node rebuilt from a pattern expression takes the
    pattern node's `loc` and `end_loc` and inherits its recorded
    side-table `end_loc` (a template-id's `>`, an operator- or
    conversion-function-id's last token, a pseudo-destructor's destroyed
    type, a concept-id's `>`) and `templates.expr_begin` (a qualifier's
    begin, or a parenthesized aggregate initialization's begin), so its
    written extent equals the pattern node's written extent whatever its
    instantiated kind (a dependent call or operator becoming
    `CXXOperatorCallExpr` or `CXXRewrittenBinaryOperator`, a
    `CXXDependentScopeMemberExpr` becoming `MemberExpr`, a
    `DependentScopeDeclRefExpr` or `UnresolvedLookupExpr` becoming
    `DeclRefExpr`, or a `CXXPseudoDestructorExpr` becoming a destructor
    `MemberExpr`). A `CXXUnresolvedConstructExpr` carries its opening `(` or
    `{` in `cold.trait_rhs_loc` (`ExprArena::unresolved_construct_open_loc`,
    WP-3724) and threads it through substitution so an instantiated
    multi-argument parenthesized aggregate `CXXParenListInitExpr` begins at
    `(` (matching direct `A(a, b)`), a single-argument aggregate functional
    cast begins at the type (matching `A(a)`), and nested templates preserve
    the delimiter. An explicit-object member call (`t.template f<int>()`)
    keeps the full call extent on the `CallExpr` (`ExprFlags::MEMBER_SYNTAX`),
    while its callee `DeclRefExpr` spans the member name (`f`, as clang).
    Statements keep the pattern statement's location.
  - *Pack expansions*: expanding a `PackExpansionExpr` in a list
    (`h(xs...)`, `h(int(xs)...)`) substitutes the expansion's pattern
    operand (without the `...`) once per element, so each expanded
    element has that pattern operand's written extent (`xs`, `int(xs)`);
    the enclosing call keeps its own extent (`h(xs...)`).
  - *Fold expressions*: an expanded non-empty `CXXFoldExpr` is wrapped
    in a `ParenExpr` carrying the fold's `(` and `)`, so the outer
    `ParenExpr` has the fold's full written extent (`(xs + ... + t)`,
    `(bool(xs) && ...)`). Each inner combination (`BinaryOperator` or
    `CXXOperatorCallExpr`) spans from its first operand's first token to
    its last operand's last token: the pattern's extent for a unary fold
    (`bool(xs)`), or the fold's body for a binary fold (`xs + ... + t`,
    `t + ... + xs`). An empty unary fold over `&&`, `||` or `,`
    synthesizes `true`, `false` or `void()` at the `...` token, whose
    extent is `...` (as clang).
  - *Nothing-written and implicit nodes*: implicit conversions,
    temporaries, default arguments (`CXXDefaultArgExpr`), implicit
    lambda capture initializers, compiler-synthesized operator and
    conversion callees, rewritten comparison internals, and
    `SubstNonTypeTemplateParmExpr` follow the bullets above.
- **Rewritten operators** (WP-3769; `a != b` as `!(a == b)`, reversed
  `b == a` / `b != a`, and comparisons `<`, `<=`, `>`, `>=`, reversed
  `<=>` through `<=>`): `CXXRewrittenBinaryOperator` has the written
  extent from its first written operand to its last (`w0 .. w1`). Its
  semantic-form outer operator (`UnaryOperator('!')`, outer
  `CXXOperatorCallExpr` or `BinaryOperator`, or reversed
  `CXXOperatorCallExpr('==')`) and its inner rewritten `CXXOperatorCallExpr`
  (`==` or `<=>`, including when its operands are in reversed order) take
  that same full written extent `w0 .. w1` (never a half-expression such
  as `a <` or `!= b`, and never an inverted range). The synthesized `0`
  operand of a `<=>` rewrite — together with any implicit conversion,
  `ConstantExpr`, or `CXXConstructExpr` wrapping it — and the synthesized
  operator callees are `None`, while written operands (including a written
  `0` in `0 < a`) keep their own written extents.
- **Expansion statements** (WP-3769; `template for`):
  `CXXExpansionSelectExpr` (the pattern initializer of the
  for-range-declaration) has nothing written and is `None`. In
  `-fkiln-dump-expr-extents` (`kiln_ast::dump::written_exprs`), an
  expanded `CXXExpansionStmt` walks its written pattern (`init`, `decl`,
  `exprs`, `range_init`, `body`) rather than its desugared `prelude` and
  `expansions`, mirroring `for_each_written_expr` and `written_stmts`.
  When a client queries `WrittenExtents` directly across an expanded
  `CXXExpansionStmt`'s `prelude` and `expansions` (in either a
  non-template function or a template specialization), written range
  initializers, enumerating element initializers, and instantiated pattern
  body expressions keep their written extents, while compiler-synthesized
  expressions (`__begin`, iterating `__iter = __begin + i` including its
  synthesized index literal and `*__iter`, destructuring `BindingDecl`
  expressions and holding-variable initializers, and destructuring element
  references or `static_cast`s) are `None`.
- **Implicit-this member access** (`x` in a member function) begins at
  the member's name; with a qualifier (`B::x`, `T::x` naming a member of
  a dependent base) at the qualifier, whose begin the parser records; a
  qualified access or `DeclRefExpr` whose begin was not recorded is
  `None`. A dependent member access kiln builds with no object at all is
  such an access too: a dependent conversion-function-id (`operator T*()`,
  ending at the conversion-type-id's last token) and a member named by a
  dependent using-declarator (`using T::f;` then `f()`: the
  declarator's qualifier is not written at the use, so it begins at the
  name, as clang's `UnresolvedMemberExpr`).
- **Node kinds may differ, extents may not.** Kiln's tree need not have
  clang's node kinds, only its extents: `&this->sf<int>` (a static
  member function template's specialization) is a resolved `MemberExpr`
  in kiln also in a template, where clang keeps an
  `UnresolvedMemberExpr`; both begin at `this` and end at the `>`
  (`tests/extents/kinds.txt` maps the kinds).
- First token: the first operand for binary, conditional, subscript,
  call, member-call, postfix and overloaded non-prefix operators, and
  the pattern of a pack expansion or a pack index; the
  node's own location for the kinds that begin with a keyword or a
  punctuator (casts, `sizeof`, `new`, `delete`, `throw`, lambdas, braced
  lists, parentheses, prefix operators); a name's qualifier begin when
  it has one.
- Last token: the stored closing token (`)`, `]`, `}`, `>` of a named
  cast is followed by its `)`) when the kind keeps one; the last operand
  for binary, conditional, C-style cast, prefix, `delete`, `co_await`,
  `co_yield` and `sizeof`/`alignof` of an expression (`sizeof(e)`'s
  parentheses are a `ParenExpr`); the list of a compound literal; the
  node itself for one-token literals, `this`, postfix operators, the
  `...` of a pack expansion and an ext-vector accessor; the last
  piece of a concatenated string literal; a plain identifier name; the
  stored last token of a name that is not one token (an operator,
  conversion or destructor name, template arguments) and of a
  pseudo-destructor's destroyed type (`p->~T`, `x.~decltype(x)`). Such
  a name with no stored end (a variable template specialization always
  has template arguments): `None`.

### 21.3 Kinds that may be `None`

The kinds for which stage 1 of `cargo xtask extents` (spec/harness.md
"Expression extents") finds a `None`, each with the reason; the
per-unit `None` counts are gated by `tests/extents/baseline.txt`, so
none of them grows unnoticed.

Two reasons recur, named here once:

- **(M) a part of a macro body**: the node's tokens are spelled in a
  `#define`; the rule of spec/lex.md "Token ranges" maps a whole
  expansion or one argument use, never a part of a body (nor a pasted
  or stringized token, spelled in a scratch buffer).
- **(W) a wrapper of a `None`**: an implicit wrapper (21.2) whose written
  node has none.

The counts are stage 1's at WP-2350 (`None` / all nodes of the kind;
`CXXDependentScopeMemberExpr` at WP-2460);
the baseline, not this table, is the gate.

| Kind | `None` | Reasons |
|---|---|---|
| `ArrayInitIndexExpr`, `ArrayInitLoopExpr` | 15/15 each | nothing written: an array member's copy in an implicit or defaulted copy |
| `ArraySubscriptExpr` | 138/1522 | M; the element accesses of a defaulted comparison |
| `BinaryOperator` | 11038/27448 | M (most: test macros over comparisons); a range-`for`'s `__begin != __end`; a defaulted comparison's operations |
| `CStyleCastExpr` | 623/2112 | M |
| `CXXBindTemporaryExpr`, `MaterializeTemporaryExpr`, `ExprWithCleanups`, `ConstantExpr`, `ImplicitCastExpr` | 2294/2930, 2430/4618, 1434/3265, 9/1180, 8891/56549 | W; M |
| `CXXBoolLiteralExpr`, `CXXNullPtrLiteralExpr`, `GNUNullExpr`, `FloatingLiteral`, `IntegerLiteral`, `StringLiteral` | 417/1912, 1/561, 1/54, 152/1029, 9938/39112, 344/2919 | M (`IntegerLiteral`: also synthesized `0` of a `<=>`-rewritten comparison) |
| `CXXConstructExpr` | 3862/6314 | M; a default construction (`S s;`, an element or member with no initializer): nothing written; zero-tag construction around a synthesized `0` in a `<=>`-rewritten comparison |
| `CXXDefaultArgExpr`, `CXXDefaultInitExpr` | 352/352, 522/522 | nothing written: the parameter's or member's default |
| `CXXDependentScopeMemberExpr` | 38/531 | M |
| `CXXFoldExpr` | 5/151 | the fold of a constrained pack (`C... Ts`, 21.2): no parentheses written |
| `CXXFunctionalCastExpr`, `CXXUnresolvedConstructExpr`, `CXXStaticCastExpr`, `CXXNoexceptExpr`, `CXXThrowExpr`, `LambdaExpr`, `OffsetOfExpr`, `TypeTraitExpr`, `UnaryExprOrTypeTraitExpr`, `CompoundAssignOperator` | 2492/5382, 94/496, 105/624, 29/171, 16/229, 45/970, 12/85, 68/1760, 141/1855, 256/1150 | M (`CXXStaticCastExpr`: one in an implicit member's body) |
| `CXXMemberCallExpr`, `CallExpr`, `MemberExpr`, `DeclRefExpr` | 2710/4809, 1472/12766, 4351/12292, 6272/45728 | M; the calls and names a coroutine, a range-`for`, a structured binding or a defaulted function makes (promise, awaiter, `begin`/`end`, `get`); the `operator()` a lambda call names; a conversion function's implicit call |
| `CXXOperatorCallExpr` | 73/1197 | M; a range-`for`'s `++__begin`/`*__begin` and a defaulted comparison's operations on class iterators and members |
| `CXXRewrittenBinaryOperator` | 1/142 | a range-`for`'s synthesized comparison of `__begin` and `__end` |
| `CXXStdInitializerListExpr` | 2/71 | W (a list sema builds) |
| `CXXThisExpr` | 2517/2921 | an implicit `this`; M |
| `CoawaitExpr` | 48/58 | an implicit `co_await` (an initial or final suspend point) |
| `ConceptSpecializationExpr` | 125/761 | a type-constraint's immediately-declared constraint (`C<X> T` is `C<T, X>`): not written as an expression; M |
| `ConditionalOperator` | 239/1025 | M; a defaulted comparison's operations |
| `DependentScopeDeclRefExpr`, `UnresolvedLookupExpr` | 34/304, 249/651 | M; an `UnresolvedLookupExpr` of a dependent operator (`m[is...]`, an operator lookup at instantiation): no name written |
| `DesignatedInitUpdateExpr` | 19/19 | the update of an earlier initializer by a later designator (`{.a = x, .a.b = 1}`): not mapped |
| `ImplicitValueInitExpr`, `NoInitExpr`, `OpaqueValueExpr` | 861/861, 26/26, 117/117 | nothing written |
| `InitListExpr` | 398/4357 | a list sema builds for an element or member with no initializer (at the enclosing `}`); a list a designator opens; M |
| `ParenExpr` | 9412/11054 | M (the parentheses of a macro body, `#define F(x) (x)`) |
| `PredefinedExpr` | 2/2 | M (a predefined function name expanded from a macro body) |
| `PseudoObjectExpr` | 5/5 | the operations a defaulted comparison makes |
| `UnaryOperator` | 1887/7590 | M; a range-`for`'s `++__begin` and `*__begin` |

### 21.4 The dump (`-fkiln-dump-expr-extents`)

With `-fsyntax-only`, one line per expression node of every written body
and initializer (function bodies; variable, field, enumerator, parameter
and template-parameter initializers; constraint and `noexcept`
expressions; template patterns, not instantiations; pattern parts of
expanded `CXXExpansionStmt`s, not their desugared `prelude`/`expansions`;
no implicit members). Written walks visit the default arguments inherited by
an explicit function-template specialization at their original spelling in
the primary template. The dump uses AST child order (`kiln_ast::dump::
written_exprs`): `<kind> TAB <file> TAB <begin> TAB <end>`, byte offsets
of `ExprExtents::written_range`, `end` exclusive. A `None` has `-` for
`end`, and for `begin` the offset of the node's own location when that
is file text (else `-`, with `-` for the file). Every printed `Some` is
a valid file range by construction (`ExprExtents::written_range`).

### 21.5 Tests

`crates/kiln_parse/tests/expr_extents.rs` (every kind of 21.2,
`explicit_object_member_calls_begin_at_the_object`,
`instantiated_expressions_keep_pattern_written_extents`,
`inherited_specialization_default_keeps_its_pattern_extent`,
`dependent_construct_instantiations_keep_extents`,
`rewritten_comparison_semantic_forms_cover_written_extent`,
`expansion_statement_expression_extents`, and the
macro cases: an argument, a whole invocation, a part of a body, a
pasted token), `tests/conformance/class.compare/rewritten-extents.cpp`,
`crates/kiln_driver/src/snap_tests.rs`
(`dependent_construct_paren_extent_pch_round_trip`),
`crates/kiln_driver/tests/front_end.rs`
(`dependent_construct_paren_extent_bmi_round_trip`),
`tests/conformance/expr.type.conv/dependent-paren-list-aggregate-run.cpp`,
`crates/kiln_parse/tests/extent_scaling.rs`
(`left_deep_add_chain`, `right_deep_assign_chain`,
`nested_conditional_chains`, `call_chains`,
`operator_and_elided_list_chains`,
`cutoff_preorder_matches_reverse_order`), `kiln_ast::expr_extent::tests`
(`written_extents_is_send`,
`extent_memo_lazy_allocation_and_exact_bytes`),
`crates/kiln_lex/tests/token_end.rs` (`token_end_scaling_is_linear`),
and `cargo xtask extents` (stage 1 in `ci`); the xtask test
`the_none_table_is_the_baselines_kinds` holds the table of 21.3 to
exactly the kinds of the baseline.

## 22. Builtin-macro literals (WP-2821)

A tooling client that compares or rewrites literals must not treat the
value of `__LINE__` or `__FILE__` as one written in the source: moving
the file or inserting a line above changes it. The builtin-macro literal
table says which builtin macro a literal came from
(`kiln_ast::builtin_literals`).

### 22.1 What is recorded

`BuiltinMacro` names the builtins whose result is one literal token
whose value is a property of the place, order, time or target of the
expansion ([cpp.predefined], clang's extensions): `__LINE__`,
`__FILE__`, `__FILE_NAME__`, `__BASE_FILE__`, `__COUNTER__`,
`__INCLUDE_LEVEL__`, `__DATE__`, `__TIME__`, `__TIMESTAMP__` and
`__FLT_EVAL_METHOD__`. The feature queries (`__has_include`,
`__has_builtin`, `__has_cpp_attribute`, `__is_target_*`,
`__building_module`, ...) are not: their value is a function of their
written operand and the configuration, and they live almost only in
`#if` (the preprocessing record keeps their values, spec/pp.md
"Preprocessing record"). `_Pragma` makes no literal.

A literal is marked when one of its tokens is

- a recorded builtin's result: written directly, reached through a user
  macro (`#define L __LINE__`), or substituted for a macro parameter
  after pre-expansion (`F(__LINE__)`, at any depth);
- made by `##` ([cpp.concat]) from operands one of which is marked
  (`CAT(1, __LINE__)` through an expanding indirection gives `125`), or
  by `#` ([cpp.stringize]) from an operand that holds a marked token
  (`STR(__LINE__)` through an indirection gives `"24"`): the token takes
  the first marked operand's builtin.

A string literal of several pieces ([lex.string.concat]) is marked when
any piece is, with the first marked piece's builtin. `STR2(__LINE__)`
without the indirection stringizes the name, `"__LINE__"`, and is not
marked; nor is a pasted `CAT(4, 2)`.

### 22.2 How it is kept

Off by default. With `PpOptions::builtin_literals` (the driver's
`-fkiln-builtin-literals`, `FrontEndOptions::builtin_literals`) the
preprocessor keeps a map from the macro location of each token it made
for a recorded builtin, a paste or a stringizing of a marked operand
(each such token has an expansion entry of its own) to the builtin;
`Preprocessor::builtin_literal_of(loc)` follows a token's
immediate-spelling chain through argument relocations to it. The map is
keyed by those locations, not by the scratch spelling, which is shared
between equal texts. The parser asks it for the tokens of each integer,
floating, character and string literal (and so of a user-defined
literal's) and enters the literal in `Ast::builtin_literals`, keyed by
the literal's own location (its first token), which an instantiated copy
keeps. Off, nothing is allocated and each literal costs one branch.

### 22.3 Reading it

`Ast::literal_builtin(e)` gives the builtin of an `IntegerLiteral`,
`FloatingLiteral`, `CharacterLiteral`, `StringLiteral` or
`UserDefinedLiteral`, `None` for any other expression, a written
literal, and every literal of a unit compiled without the option.
`BuiltinMacro::name` spells the macro; `BuiltinLiterals::iter` lists the
table.

### 22.4 Snapshots, modules

The table is the unit's own: a snapshot (PCH) writes neither the AST's
table nor the preprocessor's map (both are restored empty, the
consumer's options deciding whether its own literals are recorded), and
a module file carries none, so a literal from a precompiled header or an
imported module's image is not marked. `-fkiln-builtin-literals` is
outside the PCH identity and off in a module built in process.

### 22.5 The dump

`-fdump-ast` appends ` from <name>` to a marked literal's line
(`IntegerLiteral 'int' 17 from __LINE__`); without the table nothing
changes. Tests: `crates/kiln_parse/tests/builtin_literals.rs` (every
builtin directly; `__LINE__`, `__FILE__` and `__COUNTER__` through a user
macro and as arguments; pasted into an integer, a suffixed and a
floating literal; stringized; a middle and a last string piece; written
literals; off by default), and
`tests/conformance/cpp.predefined/builtin-literal-provenance.cpp`.

## 23. A friend's written form (WP-3164)

A `Friend` declaration's target (`FriendTarget`) is what it befriends.
In a class template a friend named through a qualifier or a template-id
is resolved, and the target alone loses what was written: the qualifier
`Bq<sizeof(sizeof(f(T())))>::` of `friend void
Bq<sizeof(sizeof(f(T())))>::g();` holds an instantiation-dependent
expression whose validity is decided per specialization
([temp.res.general]/6), though its value (and so the target) is the
same as `Bq<8>::`'s. A tooling client comparing two versions of a
template must see the difference. `kiln_ast::friend_form` keeps a
friend's written form as one row per friend that has written parts.

### 23.1 When a row exists

`DeclArena::friend_forms` holds the rows in declaration order (the
order Sema declares the friends, patterns and instantiations alike);
`ColdDeclData::friend_form` maps a `Friend` to its row. A friend has a
row, in any class (templated or not), when

- its declarator-id is qualified (`friend void N::f();`, `friend int
  B<T>::m(T);`, `template <class U> friend void A<U>::f();`);
- it carries function-relevant decl-specifiers (`constexpr`, `consteval`,
  `inline`, WP-3732: `friend constexpr int f();`, `template <class U>
  friend constexpr inline U ft(U);`);
- its unqualified function declarator is matched per specialization and
  has a dependent type or its own template-head (`friend int f(T);` in
  a class template, WP-4058);
- its declarator-id is a template-id (`friend void h<int>();`, `friend
  bool operator==<>(const X&, const X&);`, [temp.friend]/1.3);
- it names a constructor, destructor or conversion function (`friend
  Z<T>::Z();`);
- it is a qualified class friend with a template-head of its own
  (`template <class U> friend class N::X;`, `template <class U> friend
  class A<U>::In;`), or an unqualified friend class template naming an
  enclosing member class template (`template <class U> friend struct In;`,
  `FriendFormKind::Class`, `qualifier: None`, `heads` holding the
  friend's own head; WP-3737).

`friend void f(int);`, `template <class U> friend void f(U);` in a
non-templated class, and `friend class C;` without those specifiers have
none: the target declaration
(or type) is their whole written form. Likewise an unqualified
namespace-scope friend class template (`template <V v> friend struct Y;`)
has no row on either the pattern or its instantiation: instantiating the
enclosing class template builds a substituted `ClassTemplateDecl`
redeclaration whose lexical parent is the specialization, semantic parent
is the enclosing namespace, and `Ast::prev` (which follows a template's
pattern redeclaration chain like `Ast::first` and `Ast::latest`) links
into the namespace declaration's chain, so `Ast::first` of its target is
the same entity as the qualified spelling `friend struct N::Y`'s (WP-3781;
Tests: `crates/kiln_parse/tests/friend_class_template_inst.rs`,
`tests/conformance/ast/temp.friend/instantiated-friend-class-template.cpp`,
`tests/conformance/temp.friend/instantiated-friend-class-template-mismatch.cpp`,
`crates/kiln_driver/tests/friend_forms_carry.rs`). A qualified class friend without a head
of its own has none either: its target type keeps the elaborated type with the
qualifier as written (§23.2.1).

An ill-formed qualified or enclosing-member friend class template whose
template-head or requires-clause does not match its target (WP-3733,
WP-3737) keeps its `FriendForm` row (with its written qualifier and
`heads`), marks the `Friend` declaration `DeclFlags::INVALID`, and
grants no friendship — matching the existing policy for ill-formed
`[temp.friend]/5` friends (`declare_member_friend_class` /
`declare_member_friend_fn`).

A friend an instantiation declares in a class that is not itself a
pattern has a row while it is still matched per specialization
(`DEPENDENT`, below) or when it is an instantiated qualified or
enclosing-member friend class template (`FriendFormKind::Class`, whose
row carries its substituted qualifier and substituted `heads` whether
valid or `INVALID`, stored regardless of whether `written_refs` is
enabled — adding one 40-byte `FriendForm` row, one 4-byte
`friend_form_decls` entry, one `ColdMap<DeclId, u32>` entry, and one
4-byte `heads` list word over the substituted `TemplateParamList`
already built by `check_friend_class_head`; WP-3782): a fully
instantiated function friend's target is `FriendTarget::Decl` of the
exact entity (`h<int>` for `friend void h<>(T);` in `S<int>`). Such a
row is a copy of the pattern's with the substituted qualifier (and
substituted heads for a class template friend).

### 23.2 The row

`FriendForm` (40 bytes):

| field | type | meaning |
|---|---|---|
| `kind` | `FriendFormKind` (1) | `Function` (a qualified function or function template, or an unqualified one with decl-specifiers or definition lookup evidence), `Specialization` ([temp.friend]/1.3), `Constructor`, `Destructor`, `Conversion`, `Class` |
| `flags` | `FriendFormFlags` (1) | `GLOBAL` (the qualifier begins with `::`), `TEMPLATE_KW` (`Bq<8>::template t<1>`), `EVERY_SPEC` (a [temp.friend]/5 friend of every specialization: its own head deduces the qualifier's arguments), `DEPENDENT` (matched per specialization of the class, §23.3), `UNSUPPORTED` (accepted with `-Wunsupported-friend` and ignored), `FOUND_COMPLETE` (a dependent function friend’s definition lookup is complete, §23.3) |
| `specs` | `FriendDeclSpecBits` (1) | `CONSTEXPR` (`1`), `CONSTEVAL` (`2`), `INLINE` (`4`), occupying one byte of padding after `flags` so `FriendForm` stays 40 bytes (WP-3732). Token locations live in `ColdDeclData::friend_spec_locs` (`FriendDeclSpecLocs`: `constexpr_loc`, `consteval_loc`, `inline_loc`), inserted only when `specs` is non-empty (0 bytes for friends without specifiers). Ill-formed specifiers are diagnosed and not recorded: `explicit`, `virtual`, `static`, `extern`, `mutable`, `register`, `typedef`, `thread_local` are diagnosed and dropped by the parser (`'...' is invalid in friend declarations`); `constinit` is diagnosed by sema (`constinit can only be used in variable declarations`, or `... cannot be marked constinit` on a tag). `Class` friends have none (`NONE`). |
| `name` | `DeclName` | the befriended name: as written (`g`, `h`), or the special member's own name when it is known |
| `name_loc` | `Loc` | where the name is written |
| `qualifier` | `Option<NnsId>` | the nested-name-specifier as written: its `Nns::Type` components keep their sugar, so `Bq<sizeof(sizeof(f(T())))>::` holds the expression and `Bq<8>::` does not |
| `qualifier_loc` | `Loc` | where the qualifier begins |
| `args` | `Option<ArgListId>` | the template-id's arguments as written (instantiation-dependent expressions included); `Some(EMPTY)` for `f<>`, `None` without a template-id |
| `entity` | `Option<DeclId>` | §23.3 |
| `found` | `ListId` of `DeclId` | first declarations from lookup of the written name: function templates for a specialization and functions and function templates for a dependent function friend (WP-4058, §23.3); empty otherwise |
| `heads` | `ListId` of `TemplateParamListId` | the friend's own template-heads, outermost first; each head's parameters are declarations and its requires-clause is `TemplateParamList.requires` |
| `requires` | `Option<ExprId>` | the trailing requires-clause |

Ids, not copies: `heads` and `requires` are the lists and expressions a
target declaration holds, when there is one.

#### 23.2.1 Class friends

A class friend's written form is its type: `FriendTarget::Type` keeps
the elaborated type with its keyword and the qualifier as written
(`friend struct ::G;` is `struct ::G`, `friend struct
Bq<sizeof(sizeof(f(T())))>::Y;` is `struct Bq<sizeof (sizeof
(f(T())))>::Y` over `Bq<8>::Y`, and a qualified class template-id
`friend struct m::X<int>;` / `friend class m::X<T>;` / `friend class
m::template X<int>;` is `struct m::X<int>` / `class m::X<T>` / `class
m::X<int>`, WP-3723; likewise `friend typename T::template X<int>;`,
`friend struct T::template X<int>;`, and C++11 tagless `friend m::Y;` /
`friend m::X<int>;` keep their written qualifier), as clang's dump shows
it. A row adds only an own head (`Class`, with `qualifier` the same
specifier).

### 23.3 The entity

`entity` follows the written-reference referent rules (§18):

- a target `Decl(t)`: none, the target is the entity
  (`FriendFormView::entity` returns `t`);
- a specialization ([temp.friend]/1.3): the template its match chose;
  before the match (`DEPENDENT`) the one function template found, none
  when several were (the client compares `found`);
- a member template of a non-dependent class (`friend void
  Bq<8>::t<sizeof(T)>();`): that template;
- a dependent qualifier naming a specialization of class template `A`:
  the member of `A`'s primary pattern found by the name and, for a
  function, the declared type; none when the primary has no such member
  (it may be in an explicit or partial specialization);
- a constructor, destructor or conversion function: that special member
  of the class (its pattern when dependent), else none.

**With `DEPENDENT` set, `entity` is a CANDIDATE, not the referent**: what
the friend befriends is decided per specialization of its class, and an
explicit or partial specialization may make it another declaration (or
none). For a `DEPENDENT` `Function` row, `found` lists the function and
function-template entities that declarator-id lookup found at the point of
definition, before matching the signature. It unwraps using-shadows and
deduplicates entities by their first declarations, in ascending
`DeclId` order. Unqualified friends use their innermost namespace or
the eligible local scope. Qualified friends use the named scope or the
primary pattern when it is known for a dependent qualifier. Targets of
using-declarations can participate in this lookup. Such a target cannot
be the friend’s referent through that using-declaration.

`FOUND_COMPLETE` identifies an exhaustive definition lookup set, which
may be empty. An unknown qualifier such as `T::`, an undefined primary
pattern such as `Fwd<T>::` with only a forward declaration, or a
lookup set pruned when writing a declaration image (§23.5) leaves that
flag clear. The flag applies to dependent `Function` rows. A later
declaration can change the selected binding on instantiation while the
pattern's set stays the same. `found` never lists partial specialization
candidates.

The written-reference entry of a qualified friend or friend template-id
at `name_loc` has the row's entity (WP-3008, §18.4). Its entry for a
`DEPENDENT` row is `DEPENDENT` too, with the candidate as its entity
(printed `dep`). A specialization's entry keeps its found set.

### 23.4 Reading it

`Ast::friend_form(fd)` answers in three ways:

- `FriendFormAnswer::Row(view)`: the row, through `FriendFormView`
  (`kind`, `flags`, `decl_specs` / `constexpr_kind` / `is_constexpr` /
  `is_consteval` / `is_inline`, `spec_locs` / `constexpr_loc` /
  `consteval_loc` / `inline_loc`, `name`, `name_loc`, `qualifier`,
  `qualifier_loc`, `args`, `entity`, `found`, `found_complete`,
  `heads` / `head(i)` /
  `head_params(i)` / `head_requires(i)`, `requires`);
- `FriendFormAnswer::None`: the friend has no written parts (§23.1);
- `FriendFormAnswer::NotCarried`: the module image omitted the friend's
  written row (§23.5), so its form is unknown.

`DeclArena::friend_forms()` lists `(Friend, row)` pairs in declaration
order.

#### 23.4.1 Head reach (`decl_written_exprs` and `Ast::friend_head_refs`, WP-3782)

Every written expression and written reference in a friend class
template's own template-heads is reachable directly from the `Friend`
declaration without consulting location spans:

- **Own heads (`Ast::friend_own_heads(fd)`).** Outermost head first:
  `FriendForm::heads` when the friend's row has any (qualified,
  enclosing-member, and `[temp.friend]/5` class template friends, both
  pattern and instantiation), else `[info.params]` when `fd`'s target is
  `FriendTarget::Decl(t)` for a friend-declared `ClassTemplate` or
  `FunctionTemplate` (`pattern.misc().friend() != FriendKind::None`,
  covering unqualified namespace-scope friend templates and imported
  declaration-image friends).
- **Written expressions (`Ast::decl_written_exprs(fd, out)`).** For a
  `Friend` declaration, walks every head in `friend_own_heads(fd)`
  outermost first — per parameter: its type-constraint
  (`TemplateParmInfo::constraint`), nested template template parameter
  head (`TemplateParmInfo::params`, recursively), non-type parameter
  type (`TypeContext::written_exprs`), and own written default argument
  (`TemplateTables::defaults`, covering type, non-type, and
  qualified/dependent template template default arguments), then the
  head's requires-clause (`TemplateParamList::requires`) — followed by
  the friend's target type or `FriendForm` qualifier, template
  arguments, and trailing requires-clause.
- **Written references (`Ast::friend_head_refs(fd)`).** Returns a
  `FriendHeadRefs<'_>` with one `FriendHeadRefSlice<'_>` per
  `TemplateParamListId` in `friend_own_heads(fd)`, outermost head first
  (`heads()`, `head_count()`, `head(i)`, `iter()`, `len()`, `is_empty()`).
  Each `FriendHeadRefSlice<'_>` exposes `head()`, `range()` (half-open
  index range into `Ast::written_refs`), `refs()` (`&[WrittenRef]`),
  `iter()` (`(WrittenRefId, &WrittenRef)` in recording order), `len()`,
  and `is_empty()`. Ranges are recorded from the parser's open
  `HeadBuild` span (`act_on_template_params_start`..`act_template_head`)
  into `WrittenRefs::friend_head_refs` (0 bytes when `written_refs` is
  off) and aliased onto substituted friend heads during instantiation —
  never computed from source locations — so shared macro invocations
  (multiple friends from one expansion) and heads interrupted by
  `#include` attribute every name strictly to its owning friend and
  head while preserving spelling locations.

Sema matches friends from the row (spec/sema-class.md §2.4): a
specialization's name, arguments, found templates and location; a
special member's kind, head and qualifier; a [temp.friend]/5 friend's
qualifier, name, function type and requires-clause; a qualified
friend's qualifier and the context it names. Sema keeps only its own
state beside it: the substitution levels and caches of
`MemberFriends`, the `noexcept` deferral of a friend specialization
(`friend_late_exc`), and a function-to-`Friend` index
(`friend_fn_decls`).

### 23.5 Snapshots, modules

A snapshot (PCH) carries the rows, the row map, and
`ColdDeclData::friend_spec_locs` with the `Ast` (`Snap`), in order
(`pch_snapshot` `FORMAT_VERSION` 196), and carries
`WrittenRefs::friend_head_refs` in `WrittenRefsSection`
(`FORMAT_VERSION` 208, §18.10.1, WP-3782). A module declaration image
(`IMAGE_VERSION` 108; `IMAGE_VERSION` 116 for `Payload::Friend`'s
`class_row` carrying `FriendFormKind::Class` rows with their own
template-head and `K_HEAD` requires-clause, plus
`RefsRec::friend_head_refs`, §18.10.2, WP-3782) carries `specs` and
`spec_locs` on `Payload::Friend` for unqualified function/template
friends with specifiers (reconstructing their `FriendForm` row on
import), carries `FriendFormKind::Class` rows and their own
template-head (and `friend_head_refs` when `written_refs` is on) for
non-dependent qualified and enclosing-member friend class templates as
well as image-carried unqualified friend class templates (staying a
declaration image whether `written_refs` is on or off), falls back to
source replay for dependent (`[temp.friend]/5` / `MemberFriend`) or
qualified/template-id friends with specifiers (preserving their full row
and head refs), and
answers `NotCarried` for image-carried friends that lack specifiers,
`FriendFormKind::Class` metadata and dependent function lookup metadata
(`bmi_image/friend.rs`, phase 2 of the design: row WP-3230).

PCH snapshots use the existing `found` list and a bit of the existing
`FriendFormFlags` byte for the dependent function lookup set (WP-4058).
Declaration image version 131 uses friend row tags 2 and 3 for complete
and incomplete definition lookup sets of unqualified dependent function
and function-template friends. Both carry a count and the indices of
available earlier declaration records, including a zero count for an
empty set. When an entry lacks an image record, the writer retains the
other entries and records an incomplete set. The importer reuses the
target's template-head and trailing requires-clause and the binding's
candidate. Qualified dependent rows retain their qualifier and
definition lookup through source replay. Parser tests in
`crates/kiln_parse/tests/friend_forms.rs` check both definition lookup and
later binding. Driver tests in `crates/kiln_driver/tests/friend_forms_carry.rs`
exercise the PCH and declaration image.

### 23.6 The dump

`-fkiln-dump-friend-forms` (with `-fsyntax-only`, to the output, after
the other kiln dumps) prints one line per row in declaration order:

```
<friend loc> FriendForm <kind> [constexpr@<loc>] [consteval@<loc>]
  [inline@<loc>] [qualifier '<nns>'] name '<name>'@<loc>
  [args <args>] [heads <n>] [requires] [entity <decl>@<loc>]
  [found [<decl>@<loc>, ...]] [global] [template] [every-spec]
  [dependent] [unsupported] [found-complete]
```

(one line; wrapped here), positions as `line:col` in the main file and
`file:line:col` elsewhere. Tests: `crates/kiln_parse/tests/friend_forms.rs`
(dump goldens of the reproducers above and of special members,
[temp.friend]/5 friends (`UNSUPPORTED`), `::` and a non-templated class;
pairs differing only in an instantiation-dependent expression or a
head's constraint; a trailing requires-clause; `template`; the
instantiated target `h<int>`; the written-reference agreement;
`qualified_friend_class_template_id_and_types` for WP-3723;
`dependent_special_member_constexpr_specifier` and
`friend_decl_specifiers_all_kinds` for WP-3732;
`enclosing_member_friend_class_template_row` and
`ill_formed_friend_class_template_row` for WP-3733/WP-3737;
`member_friend_class_template_rows` for WP-3744),
`crates/kiln_parse/tests/friend_head_reach.rs` (macro A/B attribution,
`#include` inside a head, every covered head part, nested heads per-head
split, `O<T>::S<W>` / `O<int>::S<char>` pattern & instantiation with and
without `-DB`, qualified & unqualified in class template pattern &
instantiation, failed head substitution keeping the pattern head;
WP-3782),
`tests/conformance/temp.friend/unqualified-enclosing-member-friend-requires-lookup-{mismatch,valid}.cpp`,
`tests/conformance/temp.friend/enclosing-member-friend-requires-{lexical-param-mismatch,outer-param-valid,concrete-arg-valid}.cpp`
(WP-3782), and
`crates/kiln_driver/tests/friend_forms_carry.rs` (the dump option's
golden, a snapshot round trip in order, `NotCarried` through a module
image, `specifier_rows_survive_a_snapshot`,
`specifier_rows_survive_module_image`,
`dependent_specifier_row_survives_module_import` for WP-3732, and
`friend_head_reach_survives_pch_snapshot`,
`friend_head_reach_survives_module_image`,
`qualified_class_friend_survives_module_image`, and
`friend_head_reach_survives_module_replay` for WP-3782). A head's default argument cannot tell two rows apart in valid
code: a friend class template declaration has none, and a friend
function template declaration with one must be a definition
([temp.param]/12), which a qualified friend never is ([class.friend]/6).

### 23.7 Friend binding (WP-4003)

`Ast::friend_binding(d)` returns a `FriendBinding` for each `Friend`
declaration, including substituted declarations whose types and names
were matched during instantiation. It records the rule selected by sema
when the friend was formed, independently of the written-form table:

- `InnermostNamespace` searches the closest enclosing namespace for an
  unqualified friend declaration. The exact-scope redeclaration search
  excludes declarations in inline namespaces of that scope. A local class
  uses its closest enclosing non-class scope. When a class-template friend
  instantiates, a using-declaration in the exact scope can name a template
  outside it.
- `InnermostNamespaceSubtree` is ordinary lookup of an unqualified
  class-key friend or friend class template from the class scope, restricted
  to names that appear in the innermost enclosing namespace (WP-4009 for
  non-template friends). An inline namespace, a using-declaration or a
  using-directive can supply a candidate from a descendant. For a directive
  or directive chain, [namespace.udir]/2 places the nominated names in the
  closest namespace enclosing the directive's scope and the nominee. Names
  that appear in an outer namespace are outside the friend search, even
  when the nominee is nested inside the friend's namespace. This differs
  from Clang 19 and 22 for a non-template class-key friend. A non-template
  friend can match a using-shadow in the subtree whose target is outside it.
  Moving a using-declaration or directive can change the binding. A direct
  spelling of the same class-key target takes priority over a spelling
  reached through a directive. An exact-scope match or an introduction
  uses `InnermostNamespace`.
- `Ordinary` covers ordinary lookup of an unqualified template-id or an
  unqualified tagless friend type.
- `Qualified` covers a qualified name, including constructors, destructors,
  conversion functions, and qualified template-ids.
- `EnclosingClass` covers unqualified friends matched to an enclosing
  class's member, including a member class template (WP-3737).
- `Implicit` covers compiler-generated friends with no written lookup.

`bound` is the canonical first declaration of the selected entity. A
resolved function template-id names its specialization. When
`Ast::spec_info(bound)` returns `Some((_, info))`, `info.template` gives
the primary template. A dependent pattern can name the known candidate
template before a specialization is selected. `None` means that lookup
has no unique candidate or the type names no declaration. `via` is the
using-declaration that owns the selected using-shadow, when one was
selected. A dependent, unresolved lookup can have no unique candidate or
using-declaration. Its candidate paths are retained until matching selects
one during substitution. `introduces` records the declaration created at
that stage. A non-dependent class-key friend without its own template head
can introduce a namespace tag while parsing the pattern. Its instantiation
binds the same existing tag. An unqualified function or class-template
friend whose declaration is deferred reports false in the pattern, and an
instantiation reports true when its lookup creates the declaration.

`FriendBinding::status()` distinguishes a recorded entity (`Bound`),
an absent entity awaiting matching (`DeferredToInstantiation`), and
an absent entity without that deferral status (`Unresolved`). A known
pattern candidate is `Bound` for this query. Unqualified friend class
templates, friend function templates, and non-template friend functions
in class template patterns can defer even when there is no written
`FriendForm`. A fully matched instantiation reports its own status
(WP-4560).

Bindings use one cold row per friend, with a twelve-byte value holding the
rule, optional declaration IDs, introduction flag, and deferral flag.
PCH first carried these rows in format 232 and carries the deferral flag
in format 260. Declaration images carry the same binding for supported
friend records, with record indices for the optional declarations. Image
version 147 stores the deferral flag in bit 6 of the binding flags byte.

`-fkiln-dump-friend-bindings` prints `<friend loc> FriendBinding <rule>
bound=<decl>@<loc> [template=<primary>@<loc>] [via=<using-decl>@<loc>]
introduces=<bool>` with `-fsyntax-only`. The bound field is `none` without a
declaration. A deferred binding prints `status=deferred-to-instantiation`
before `introduces`. A bound function specialization also prints its primary
template.
Names retain inline namespace components. Locations use the conventions in §23.6.
Tests cover lookup rules and instantiation in `kiln_parse/tests/friend_forms.rs`
and PCH and module image carriage in `kiln_driver/tests/friend_forms_carry.rs`.

### 23.8 Friend binding under a view (WP-4001)

`FriendView::binding(friend, as_if)` answers, for a `Friend` declaration of the
unit and a view V, what that friend declaration (with its name written
`Q::name` when `as_if` is given) binds in the programs V stands for (§4.3.1:
each added declaration pasted anywhere in an opening of its destination). If P′
is well-formed apart from the queried friend's own match and the answer is not
a refusal, then on P′: `Bound { declared_before: Yes }` is the entity the
friend declares or names. `Bound { declared_before: Depends }` never means the
friend binds a different entity, for any kind of friend. For a friend that may
introduce (an unqualified function, function template or class-key friend
matched in its innermost enclosing namespace), the friend's entity is `entity`
in every P′: where the paste puts the friend first, it introduces the entity
and the later declaration of the same signature redeclares it
([namespace.memdef]/3), so the answer is still `entity` and only
`FriendBinding::introduces` differs. For every other friend (qualified,
template-id, type), it binds `entity` where P′ declares `entity` before the
friend and binds nothing otherwise. `Introduces` means no other declaration of
the friend's entity exists; `NotFound` and `Ambiguous` mean the friend matches
nothing or several; `Found(list)` means the friend binds a member of the list
or nothing (for a `DEPENDENT` row: lookup finds a subset of the list), the
choice left to template partial ordering and constraints, which the view does
not decide. Entities are compared as redeclaration chains, not by
`FriendBinding::bound`. For a namespace-qualified friend (as written or under
`as_if`), Kiln enters the qualifier's declarator scope after the declarator-id
([dcl.meaning]), pushing `Q′` and its enclosing namespaces up to the first
namespace enclosing the friend's own namespace `N′` above the befriending class;
every unqualified name after the declarator-id is therefore also verified
against those pushed scopes (including their inline namespaces and transitive
using-directives) and refused (`-F:q-name`) whenever a different entity of that
name may shadow or rebind it. A refusal is retried on the exact path (§4.3.3).
Accept arms are closed and deny by default; each has a tally name, a generator
carrier and a live negative twin.

## 24. Function-name spans (WP-3280)

`__PRETTY_FUNCTION__`, `__FUNCTION__`, `__func__`,
`__builtin_FUNCTION()` and `std::source_location::function_name()`
produce bytes such as `void ns::C<ns::S>::f(T) [T = ns::S]`. A tooling
client that renames an entity must know which of those bytes name which
declaration. `kiln_ast::fn_names` keeps, when asked for, one record per
distinct (string, function) pair: the byte range of every declaration
name the printers wrote, and the declaration it names. The strings
themselves are unchanged (clang 19/22 parity as before); the table is a
side record of how they were printed.

### 24.1 Opt-in

`-fkiln-fn-names` records the table; `-fkiln-dump-fn-names` records and
prints it (§24.6). `FrontEndOptions::fn_names` is the in-process form,
`ParseOptions::fn_names` the parser's. Off by default: no table, no
marker, no work beyond a flag test per string. The options are not part
of a snapshot's identity (spec/pch.md "Identity"), and a module built in
process for an importer records nothing (§24.8). With the environment
variable `KILN_FN_NAMES_VERIFY=1` the table is on and every record is
self-checked as it is made (§24.7).

### 24.2 What is recorded

Every string the predefined-name printer makes for a function: the
literal of a `PredefinedExpr` (`__func__`, `__FUNCTION__`,
`__PRETTY_FUNCTION__`), the made string of a source-location builtin of
role `Function` or `PrettyFunction` (`__builtin_FUNCTION()`, the
`_M_function_name` of `__builtin_source_location()`'s `__impl` object,
per use, WP-3000), and the pretty name of a contract site's function
(reached through `get`, below). A string made for no function (`""`,
`top level`) has no record. Strings the source spells, reflection names
and diagnostic text are not covered.

### 24.3 The entry (16 bytes, a `size_of` unit test)

`FnNameSpan { lo: u32, hi: u32, entity: Option<DeclId>, role: u8,
flags: u8, depth: u16 }`: the bytes `[lo, hi)` of the string name
`entity`.

- `role` (`FnNameRole`): `Scope` (a namespace, class or function before
  the name), `Name` (the function's own name), `Return`, `Param` (a type
  in the parameter list, as the pattern writes it), `Binding` (a
  template parameter's name in `[P = A, ...]`), `Arg` (a name in a
  bracketed argument `A`).
- `flags`: `DEPENDENT` (1: a dependent name; `entity` is `None`),
  `SYNTHESIZED` (2: an unnamed spelling such as `(anonymous namespace)`,
  `(lambda)`, `(lambda at F:L:C)`, `(unnamed struct at F:L:C)`; always
  has an entity), `CLASS_NAME` (4: a constructor's or destructor's class
  name, the `~` excluded), `QUALIFIED` (8: the entry, or the `~` before
  a destructor's, follows `::`, and the `::` follows the previous entry at
  the same depth directly or after that entry's `<...>` arguments or
  `(...)` parameters: `C` in `ns::C`, `f` in `C<int>::f`, `L` in
  `loc()::L`), `INVENTED` (16: the `x` of an abbreviated
  template's `x:auto`, naming the function parameter). Bit 32 is
  reserved.
- `depth`: nesting inside an enclosing entry's template argument list,
  conversion target or scope function's parameter list; the owner of an
  entry at depth `d > 0` is the nearest earlier entry at `d - 1`
  (`FnNameView::owner`).

Entries are sorted by `lo`, nest properly and never overlap at one
depth. Each entity is normalised as §18's entries are: `Ast::first(d)`
of the declaration printed (one id for every name of one namespace or
class). The record key's function stays the declaration the string was
printed for.

### 24.4 Which tokens get entries

Every declaration name the printers write gets exactly one entry over
exactly its bytes, and the entity is the declaration whose name was
written. Keywords, builtin types, punctuation, `virtual `/`static `,
cv- and ref-qualifiers, `...`, literal values, `<dependent type>`,
`auto`/`decltype(auto)` and the `:auto` of `x:auto` get none.

- Namespaces: one `Scope` entry per printed component; an inline
  namespace is not printed; `(anonymous namespace)` is one synthesized
  entry.
- Classes in the scope: the record printed (for `C<ns::S>::`, the
  specialization; `Ast::spec_info` gives its template), its canonical
  arguments one depth in.
- The function's name: the identifier; an operator is one entry over
  `operator==`, `operator()`, `operator new`, `operator""_x`; a
  conversion function is one entry over `operator <type>` with the
  type's names one depth in (the target is the name's type, printed
  canonical: `operator W<S>` names the specialization `W<S>`, while a
  written return type `W<S>` names the template); a constructor's or destructor's class name,
  `CLASS_NAME`.
- Lambdas: the closure is a synthesized `Scope` over its spelling
  (`(lambda)` with clang 22, `(anonymous class)` under
  `-fclang-compat=19`), the call operator the `Name` `operator()`; as a
  type, `(lambda at F:L:C)` is one synthesized entry, path included.
- A function as a scope (a local class's member): a `Scope` entry for
  the function, the names of its printed parameters one depth in. The
  parameters print as their declarations write them (spec/sema.md §7.8),
  so a typedef or alias names the typedef or alias and a `decltype`
  operand's names their declarations; an instantiation's are the
  written types with its arguments substituted (WP-3402).
- Return and parameter types are printed as the pattern writes them: a
  typedef or alias name names the typedef or alias, a template-id the
  alias or class template (arguments one depth in), an injected-class-name
  the pattern record, a template parameter the pattern's parameter
  (an unnamed one, printed `type-parameter-D-I`, is synthesized).
- Dependent names: `DEPENDENT`, no entity; their non-dependent parts
  keep theirs.
- `[P = A, ...]`: `P` is a `Binding` of the template parameter (the
  same id a `Param`/`Return` entry of it carries); `x:auto`'s `x` is an
  `INVENTED` binding of the function parameter; `A` is printed
  canonical, so its type entities are namespaces, classes, enums and
  closures, never aliases; value arguments carry the names the constant
  printer writes (enumerators, variables, members); a pack's elements
  stay at the pack's depth.

Example, `void ns::C<ns::S>::f(T) [T = ns::S]`:

```
[5,7)   scope ns
[9,10)  scope C -> ns::C<ns::S>, q
[11,13) scope ns, d=1
[15,16) scope S, d=1, q
[19,20) name f, q
[21,22) param T -> template parameter T of C
[25,26) binding T -> the same parameter
[29,31) arg ns
[33,34) arg S, q
```

### 24.5 Reading it

`Ast::fn_names` holds the table: `is_on`, `get(lit, function)`,
`len`, `entry_count`, `iter(ast)`, `unrecorded_prefix()`. The accessors
return a `FnNameView { function, lit, bytes, spans, offset }`, with
`text(i)`, `owner(i)`, `qualifier(i)` and `visible(len)`, which clips
the entries to the `len` bytes from `offset` (the view of a client
holding a pointer into the string) and marks every clipped entry
`partial` (never dropping one silently).

- `fn_name_of_string(lit, origin, offset)`: the fields of a
  `PtrBase::StringLit` pointer and its byte offset, as a client meets
  them walking a constant.
- `fn_name_of_value(v)`: the same for a frozen pointer scalar.
- `fn_name_of_predefined(e)`: a `PredefinedExpr`'s string.
- `fn_name_at_use(u, FnNameAt::Function | FnNameAt::Location)`: the
  function name at a source-location use (`SourceLocExpr`,
  `CXXDefaultArgExpr` or `CXXDefaultInitExpr` with values, WP-3279):
  `__builtin_FUNCTION()`'s string, or the `__impl` object's
  `_M_function_name`.

With the table on, the answer is `None` exactly when:

1. the origin is neither a made string of role `Function` or
   `PrettyFunction` nor a `PredefinedExpr`'s literal (a literal the
   source spells, a reflection or contract string, a file name);
2. the string names no function (`""` or `top level` outside one);
3. the string was made in a restored PCH prefix (`unrecorded_prefix()`
   is then true), or it is the literal of a `PredefinedExpr` in a body
   read from a module image (no carriage yet, row WP-3340);
4. `offset` is past the end of the string;
5. for `fn_name_of_predefined` and `fn_name_at_use`: the node is not of
   the asked kind, or has no values (a dependent `PredefinedExpr` in a
   pattern, a use whose default holds no source-location builtin), or
   `Location` is asked of a use with no `__impl` object.

Off, every accessor answers `None`. A string the Oven builds from these
bytes (a copy, a `std::string`) is a new object with no entries: only a
pointer into the made string itself carries them. Two calls of one
function with different deduced arguments (`f(1)`, `f(1L)`) are two
functions and two records; two uses of one default argument in one
function share a string and a record.

### 24.6 The dump

`-fkiln-dump-fn-names` (with `-fsyntax-only` or a compile, to the
output, after the other kiln dumps) prints the records in `iter(ast)`
order: by the function's location, then the bytes, then the function's
key name (spec/types.md §12.1), a function of the source only:

```
fn-name '<bytes>' of <function>@<loc>
  [lo,hi) <role> '<text>' -> <entity>@<loc> [d=N] [q] [dep] [synth] [class-name] [invented]
```

`<entity>` is `(dependent)` for a dependent entry; a specialization is
printed with its canonical arguments (with `exact_floats`, WP-3883,
while `<bytes>` stays in clang form), a parameter unqualified. Positions are
`line:col` in the main file and `file:line:col` elsewhere. After a
restored PCH the dump starts with `fn-names: strings of the restored
prefix have no records`.

### 24.7 How it is recorded, and the self-check

The printers are the ones that make the bytes: with a sink
(`FnSpanSink`) they write in-band markers (private-use characters of
plane 15: an open marker carrying the entry's index, a close marker,
and group markers around template argument lists and a scope function's
parameters) at `AstNames::write_name`, the unnamed spellings, the type
printer's dependent identifiers and template parameter names. The
markers move with the bytes through every splice; `FnSpanSink::strip`
removes them in one pass and computes ranges, depth and `QUALIFIED`.
Without a sink no marker is written. When a (string, function) pair is
first made with the table on, sema prints it a second time with a sink
and keeps the record only if the stripped bytes equal the string's.

`fn_names::verify` checks a record: bounds and order, proper nesting,
that an entry has an entity exactly when it is not `DEPENDENT`, that the
entity exists, that a plain entry's bytes are its entity's identifier,
and the converse: every identifier in the bytes outside all entries
(not part of a number, character or string literal) is in a closed list
of keywords, builtin type spellings and fixed printer words, or a
builtin type family (`__SV`, `__clang_sv`, `__rvv_`, `__builtin_`); a
builtin type spelled with a scope (`std::meta::info`, the reflection
type, which has no declaration) is skipped whole when none of it is in
an entry (WP-3402).
Under `KILN_FN_NAMES_VERIFY=1` a mismatch or a failed check is the error
`sema_fn_names_verify_failed`. The lane runs over `tests/conformance`
(`KILN_FN_NAMES_VERIFY=1 cargo xtask test tests/conformance`: every
compile inherits the variable) and over `<bits/stdc++.h>` with
`_GLIBCXX_ASSERTIONS`.

### 24.8 Snapshots, modules, cost

Stage A does not carry the table. A snapshot (PCH) restores none
(`Snap` skips it; `FORMAT_VERSION` 178 only for the new diagnostic id
of the self-check, which the schema hash covers), and a consumer that
records sets `unrecorded_prefix`: the strings made by the prefix have no
records, those made after it do. A module image carries none
(`IMAGE_VERSION` unchanged): an importer's own strings are recorded, a
`PredefinedExpr` in an imported body is not. Carriage of both is row
WP-3340.

Cost: off, nothing. On, 16 bytes per entry plus a 16-byte record and an
index slot per string, the `fn_names` row of `-fkiln-memory-report`.
Measured with `-std=c++26 -D_GLIBCXX_ASSERTIONS -fsyntax-only` (WP-3280):
`#include <bits/stdc++.h>` alone makes 93 records with 699 entries,
`fn_names` 14916 bytes live (19856 reserved) of 43.27 MB; a unit that
also uses `vector`, `map`, `sort`, `regex` and `format` makes 118 records
with 1028 entries, 21148 bytes live (35648 reserved) of 49.94 MB. The
total live memory differs, flag off against on, by exactly the row; off,
there is no row. Both pass the self-check.

Tests: unit tests in `crates/kiln_ast/src/fn_names.rs` (entry size,
marker round trip, depth, malformed markers, clipping, the converse
check), `crates/kiln_parse/tests/fn_names.rs` (the accessors, per-use
strings, deduction, contracts, off), and the `fn-names:` goldens under
`tests/conformance/fn_names/`.

## 25. Static-initialization facts (WP-3650)

A tool that reads the AST (a binding generator, a refactoring tool) needs
to know, for each variable of static or thread storage duration, what
code generation will do with it: run an initializer at program start or
not, register a destructor or not. Without the facts it must evaluate
the initializers again and can disagree with the compiler. With
`-fkiln-static-init-facts` (`FrontEndOptions::static_init_facts`,
`ParseOptions::static_init_facts`, the transient `Ast::static_init_facts`)
sema records both on the variable, and code generation reads them
instead of deciding again, so the two agree by construction. Off by
default: off, nothing is recorded, nothing is evaluated beyond what was
before, and the IR is unchanged.

### 25.1 The rule (what code generation does)

For a variable `v` of static or thread storage duration with a
definition and initializer `e` (`kiln_codegen` `fold::prepass`):

- **Initialization** ([basic.start.static], [basic.start.dynamic]):
  - no initializer, or a trivial default construction: zero-initialized,
    *constant*;
  - `e` is a constant initializer ([expr.const]/2: evaluated as a
    constant expression in a manifestly constant-evaluated context,
    float UB folded, leaked allocations allowed as clang folds them) whose
    value holds no address of an automatic object: *constant*, the
    value is emitted;
  - otherwise, when `v`'s type is arithmetic, enumeration, pointer,
    pointer to member, vector, or `e` is an initializer list, and `e`
    folds outside a constant context (clang
    `ConstantEmitter::tryEmitPrivateForVarInit`; integer-pointer casts
    allowed): *early static* ([basic.start.static]/3), the folded value
    is emitted and no initializer runs. A static local in a function
    whose floating-point environment a fold must not assume is never
    folded so;
  - otherwise *dynamic*: an initializer runs at program start (a
    namespace-scope or static member variable, ordered or unordered per
    [basic.start.dynamic]), on first use (a static local, guarded), or
    per thread (`thread_local`).
- **Destruction** ([basic.start.term]):
  - a trivially destructible type, or a reference: *trivial*, except a
    reference whose dynamic initialization materializes a static or
    thread temporary ([class.temporary]/6) with a non-trivial destructor
    and no constant value: that temporary's destructor is *registered*;
  - a type with a non-trivial destructor whose destruction of the
    constant value is a constant expression ([expr.const]/7, evaluated in
    a manifestly constant-evaluated context only when `v` is
    constant-initialized): *constant*, nothing is registered;
  - otherwise *registered* (`__cxa_atexit`, `__cxa_thread_atexit` for a
    `thread_local`). `[[clang::no_destroy]]` and
    `-fno-c++-static-destructors` still suppress the registration in code
    generation; the fact records the kind before them.

### 25.2 When it is recorded

At the end of the translation unit, after its pending instantiations
(`Parser::end_translation_unit` → `Sema::record_static_init_facts`), for
every `Var` and `VarTemplateSpecialization` declaration that is a
definition, has static or thread storage duration, a non-dependent type,
and no template pattern among its contexts: namespace-scope and static
member variables, instantiated static data members of class templates,
variable template specializations, static and `thread_local` locals
(including those of instantiated function templates). Not in C (no
dynamic initialization) and not in a prefix (a precompiled header: the
unit that includes it records its own). Each entity is decided once,
on the declaration that holds its initializer (else its definition);
`Ast::static_init_fact(d)` reads it from any redeclaration.

Each variable is evaluated at most once. A variable whose `VarData.eval`
is already written (§9.2: `constexpr`, `const` integral) reuses it; for
any other the constant-initialization result is written to `eval` then
(`Value(id)` or `NotConstant`; a resource limit writes nothing), as
clang's `CheckCompleteVariableDeclaration` caches it. Code generation
emits a *constant* variable's value from `eval`, and reruns only the
early-static fold (the same `Oven::fold_static_fallback` the decision
ran). Writing `eval` for such a variable is the one change the option
makes beyond the fact: an `eval` value read later (debug info of a
static data member, a lax fold of a `const` object) is the same value
code generation would have folded.

Not decided, `NotEvaluated(why)` (code generation then decides on its
own as before): `invalid` (an invalid declaration), `init-errors` (an
initializer with errors), `step-limit`, `depth-limit`, `memory-limit`
(the evaluation hit a budget), `stack` (too little native stack, or a
variable caught mid-evaluation), `flexible-array-member` (a GNU flexible
array member given elements: folded apart from the object),
`fp-environment` (a static local whose initializer is not constant, in a
unit with an environment-dependent floating-point state). A
value-dependent initializer has no fact.

### 25.3 Storage

`kiln_ast::static_init::StaticInitFact { init: StaticInit, destruction:
Option<StaticDestruction> }`, in spare bits 16 to 23 of `VarSpec`
(`VarSpec::static_init_fact`, `DeclArena::set_static_init_fact`): bits 16
to 18 the initialization (0 none, 1 constant, 2 early static, 3 dynamic,
4 not evaluated), 19 to 21 the reason, 22 and 23 the destruction (0
undecided, 1 trivial, 2 constant, 3 registered). No node grows; a
round-trip unit test covers the encoding.

### 25.4 Dump

With the option on, a `VarDecl` line with a fact ends in
` static-init=<constant|early-static|dynamic|not-evaluated(<why>)>` and,
when decided, ` static-destroy=<trivial|constant|registered>`. Off, the
dump is unchanged.

### 25.5 Snapshots and modules

The option is not part of a snapshot's identity (spec/pch.md
"Identity"). A prefix records no facts, so a snapshot holds none (the
`VarSpec` bits are carried raw; `FORMAT_VERSION` unchanged). A module
image never carries them: its writer masks them
(`VarSpec::without_static_init_fact`, `IMAGE_VERSION` unchanged), and an
importer's own definitions get its own facts.

### 25.6 Self-check

`KILN_STATIC_INIT_FACTS=1` in the environment turns the option on for
every compile to code (not `-fsyntax-only`, whose dumps would change):
`KILN_STATIC_INIT_FACTS=1 cargo xtask test tests/codegen` checks that
code generation reading the facts gives the IR it gives deciding alone.

Tests: `crates/kiln_ast/src/static_init.rs` (encoding round trip),
`crates/kiln_driver/tests/static_init_facts.rs` (every kind, the IR the
same with the option on and off).

## 26. Written extents of statements (WP-3702)

Every statement of a finished tree that stands for written source tokens has
an exact written extent: the first token through the last token of the
statement as written, **including the terminating `;`** where the grammar of
the statement ends in `;`. The guarantee is the exact-or-`None` rule of
§21.1: a `Some` is exact and never falls back to `StmtNode.loc`; a `None`
means nothing is written (a compiler-synthesized or error-recovery node) or
the written extent cannot be expressed as one file range (e.g. a part of a
macro body).

### 26.1 API and macro rule

- **Tree view** (`kiln_ast::stmt_extent::StmtExtents`): built once over
  `&Ast` (`StmtExtents::new(ast)` or `StmtExtents::from_exprs(ast, exprs)`
  to share a `WrittenExtents`). `StmtExtents::get(s) -> Option<(Loc, Loc)>`
  returns the token locations of the first and last written tokens of `s`;
  either may lie in a macro expansion. A defaulted special-member body
  returns its clang-compatible anchor in both positions.
- **Client view** (`kiln_parse::StmtExtents`): built over `(&Ast, &SourceManager, &Interner, LexOptions)`.
  `written_extent(s) -> Option<(Loc, Loc)>` applies the one-file-range rule
  of §21.1 (`kiln_lex::token_range_split`, rejecting scratch buffers), so a
  `Some` always maps to one file range; `written_range(s) -> Option<(FileId, u32, u32)>`
  returns that file and half-open byte range `[begin, end)`.

### 26.2 Per-kind rules and terminating `;`

All 26 `StmtKind`s of §6 are covered:

- **Statements ending in `;`** (recorded end token is the terminating `;`):
  - `ExprStmt`: first token is the inner expression's first token
    (`WrittenExtents::get(e)?.0`), last token is the terminating `;`.
  - `DeclStmt`: first token is the declaration's lead token (including
    leading C++11/GNU attributes such as `[[maybe_unused]] int x = 1;`, and
    the `decltype` of `for (decltype(s)::type i = 0; ...)`), last token is
    the terminating `;` — covering simple declarations, `using`, namespace
    aliases, `static_assert`, GNU `__label__`, and init-statements of `if`,
    `switch`, `for`, and `template for`. Exception: a C++26 `consteval { ... }`
    block is a `DeclStmt` whose grammar has no `;` and ends at its closing `}`.
  - `NullStmt`: written `;` has `(loc, loc)` (its `;` is recorded in
    `end_locs`). Error-recovery `NullStmt`s (e.g. dropped sub-statements)
    and C++23 trailing-label synthetic `NullStmt`s record no `end_loc` and
    return `None`.
  - `ReturnStmt`, `CoreturnStmt` (written), `BreakStmt`, `ContinueStmt`,
    `GotoStmt`, `IndirectGotoStmt`, `DoStmt` (`do ... while (e);`),
    `GCCAsmStmt`, and `ContractAssertStmt` (`ContractKind::Assert`): first
    token is `StmtNode.loc`, last token is the recorded terminating `;`.
    `ContractAssertStmt` of kind `Pre`/`Post` (function-declarator contract
    specifiers, not statements) returns `None`.
  - Missing `;` under error recovery records no `end_loc` and returns `None`.
- **Compound and enclosing statements** (end token derived from `rbrace` or
  last sub-statement, zero extra storage):
  - `CompoundStmt`: `lbrace` (`StmtNode.loc`) through `rbrace` (when
    `lbrace != rbrace` and valid). Defaulted special-member bodies use
    the anchor below.
  - `IfStmt`: `if` through the `else` branch if present, else the `then`
    branch (or the pattern's recorded end in an `if constexpr`
    specialization whose trailing branch was discarded).
  - `SwitchStmt`, `WhileStmt`, `ForStmt`: keyword through `body`.
  - `CaseStmt`, `DefaultStmt`, `LabelStmt`: keyword or label name through
    the sub-statement; for C++23 trailing labels before `}` (`L: }`,
    `case 1: }`, `default: }`) whose sub-statement is a synthetic `NullStmt`,
    the recorded `:` token is the end.
  - `AttributedStmt`: attribute start through `sub_stmt`.
  - `CXXTryStmt`: `try` through the last handler's `CXXCatchStmt`;
    `CXXCatchStmt`: `catch` through its `catch_block`.
- **Desugared and compiler-synthesized statements**:
  - `CXXForRangeStmt`: `for` through `body` (its desugared `__range`,
    `__begin`, `__end`, and loop variable live in `RangeForData` as
    `DeclId`s, not `DeclStmt`s).
  - `CXXExpansionStmt`: `template` through the pattern `body`; its
    desugared `prelude`, synthesized `expansions` compounds, and the
    leading synthesized declaration statements of each expansion compound
    (the first two for iterating expansions, the first one otherwise) are
    marked unwritten and return `None` (while the instantiated body inside
    each compound, even when it is itself a `DeclStmt`, retains the pattern
    body's extent).
  - `CoroutineBodyStmt` and all its synthesized slots (`promise_stmt`,
    `on_exception`, `on_fallthrough`, `return_stmt`,
    `return_on_alloc_failure`, `param_moves`) and any implicit `CoreturnStmt`
    (`coreturn_is_implicit`) return `None`; the written body and written
    `co_return` statements keep their extents.
  - The outer `CompoundStmt` of a defaulted special member or comparison
    uses the last byte of the `default` keyword for an in-class definition
    and the final declarator token for an out-of-line definition. An
    implicit special member uses its declaration location. An implicit
    `operator==` uses the body anchor of the `operator<=>` that generated
    it (WP-4566). The fallback to the instantiated pattern preserves
    the anchor on specializations. The byte range measures the token
    at the anchor, so an in-class `default` contributes only its final
    `t`. The one-file rule still applies inside macros. Generated child
    statements and other synthesized function bodies return `None`.
- **Instantiated statements**: `Substituter::stmt` copies the pattern's
  recorded `end_loc` onto rebuilt statements, and `Substituter::if_stmt`
  records the pattern `IfStmt`'s end on an `if constexpr` specialization
  whose trailing branch was discarded, so instantiated statements retain
  their pattern's exact written extent (matching §21.2 for expressions).
- **Difference from clang's `-ast-dump=json`**: clang includes `;` on
  `DeclStmt` and `NullStmt`, but omits `;` on `ReturnStmt`, `CoreturnStmt`,
  `BreakStmt`, `ContinueStmt`, `GotoStmt`, `IndirectGotoStmt`, `DoStmt`,
  `GCCAsmStmt`, and expression-statements (which clang dumps as the bare
  expression without an `ExprStmt` wrapper), and therefore also omits `;` on
  enclosing statements (`IfStmt`, `SwitchStmt`, `CaseStmt`, `DefaultStmt`,
  `WhileStmt`, `ForStmt`, `CXXForRangeStmt`, `LabelStmt`, `AttributedStmt`)
  whose last sub-statement is one of those.

### 26.3 Kinds that may be `None`

The statement kinds for which stage 1 of `cargo xtask extents`
(spec/harness.md "Expression extents") finds a `None`, gated by
`tests/extents/baseline.txt` alongside §21.3's expression table (checked by
`the_none_table_is_the_baselines_kinds`; **(M)** = part of a macro body, as
in §21.3):

| Kind | `None` | Reasons |
|---|---|---|
| `CaseStmt`, `GotoStmt`, `LabelStmt` | 134/671, 130/177, 68/140 | M |
| `CompoundStmt` | 642/19948 | M; synthesized bodies without an anchor and compounds of expansion statements |
| `CoreturnStmt` | 23/41 | implicit `co_return;` (`on_fallthrough`) synthesized at coroutine fallthrough |
| `CoroutineBodyStmt` | 26/26 | nothing written: compiler-synthesized coroutine body wrapper |
| `DeclStmt` | 167/7598 | M; coroutine `promise_stmt` and `param_moves` |
| `ExprStmt` | 1786/10325 | M; coroutine `on_exception`; statements in defaulted function bodies |
| `ForStmt`, `IfStmt` | 9/431, 483/1582 | M; statements in defaulted special-member and defaulted comparison bodies |
| `NullStmt` | 1/92 | C++23 trailing-label synthetic `NullStmt` (`L: }`, `case 1: }`, `default: }`) |
| `ReturnStmt` | 562/11449 | M; coroutine `return_stmt`; statements in defaulted function bodies |

### 26.4 Storage and carriage

`StmtNode` stays 16 bytes (pinned by `stmt_node_stays_sixteen_bytes`). The
end token of statements that need one is stored in a sparse, strictly
ascending `StmtArena::end_locs: Vec<(StmtId, Loc)>` (8 bytes per entry,
O(1) append in monotonic parse order, binary search on lookup; memory row
`stmts.end_locs`). Compound and enclosing statements store no entry.
The tree view derives defaulted function anchors from the declaration
location, recorded declarator end, or synthesized comparison body location.
PCH stores these locations. The declaration image carries the explicit
ends in `declocs` (spec/modules.md §11.11).

- **Why stored rather than lexed**: `kiln_ast::stmt_extent::StmtExtents::get`
  operates on `&Ast` alone (no `SourceManager`/`Lexer`), `DeclStmt` has no
  derived end token when `-fkiln-decl-extents` is off, a `;` expanded from a
  macro (`#define SEMI ; return 2 SEMI`) cannot be recovered by raw file
  lexing, `GotoStmt` stores only its `LabelDecl` (located at `L:`, not the
  `goto` site), and storing `;` on written `NullStmt` cleanly separates
  written `;` from synthetic/error-recovery `NullStmt`s.
- **Snapshots and modules**: PCH snapshots carry `stmts.end_locs`
  (`FORMAT_VERSION` 194, checked for strictly ascending in-bounds ids in
  `StmtArena::check_restored`). Module image layout (`IMAGE_VERSION` 106) is
  unchanged.
- **Cost**: on `#include <bits/stdc++.h>` (`-std=c++23 -fsyntax-only
  -fkiln-memory-report`), `stmts.end_locs` holds 40,563 entries = 324,504 B
  live (524,288 B reserved), +0.76% of the 42.67 MB total live heap;
  `stmts.nodes` is unchanged at 72,415 nodes / 1,158,640 B.

### 26.5 Dump and tests

- **`-fkiln-dump-stmt-extents`** (with `-fsyntax-only`): prints one line
  per statement of every written body (`kiln_ast::dump::written_stmts`,
  mirroring `written_exprs` without eliding `ExprStmt` and walking only the
  pattern parts of expanded `CXXExpansionStmt`s), in the same four-field
  tab-separated format as `-fkiln-dump-expr-extents` (§21.4).
- **Tests**: `crates/kiln_parse/tests/stmt_extents.rs` (all 26 `StmtKind`s,
  terminating `;`, `consteval { ... }`, C++23 trailing labels, C++26
  expansion and contract statements, coroutines, macro statements,
  instantiated templates including `if constexpr`, error recovery, defaulted
  bodies, and `for (decltype(...)::type ...)`) and `cargo xtask extents`
  (stage 1 in `ci`, comparing both expressions and statements across
  `tests/conformance` with 0 mismatches).


## 27. Written extents of clauses (WP-3703)

For tooling clients (requested by a tooling client), kiln provides exact
written extents for the five list/clause constructs that sit between
declarations (§19), expressions (§21), and statements (§26), together with
their list punctuation (`:`, `,`, `<`, `>`, `[`, `]`):

1. **Mem-initializer lists** (`:` and each mem-initializer + `,`).
2. **Base-specifier lists** (`:` and each base-specifier + `,`).
3. **Template argument lists** (`<`, each written template argument + `,`,
   and `>`, including split `>>`).
4. **Lambda capture lists** (`[`, capture-default + `,`, each explicitly
   written capture + `,`, and `]`).
5. **Attribute specifiers** (`[[...]]`, `__attribute__((...))`,
   `__declspec(...)`, `alignas(...)`), each attribute inside them + `,`, and
   what each specifier appertains to — including attributes sema drops.

A `catch` handler's written extent (`catch (...) { ... }`) is already covered
by `StmtExtents` (§26) and is not duplicated here.

### 27.1 Client view and guarantee

`kiln_parse::clause_extent::ClauseExtents::new(&ast, &sm, &interner, lex_opts)`
reads `Ast::clause_extents` (`kiln_ast::clause_extents::ClauseExtents`) and
maps every `(first, last)` token-location pair (and every punctuation token)
to a one-file half-open byte range `(FileId, u32, u32)` using
`kiln_lex::token_range_split` (§21.1, spec/lex.md "Token ranges").

- **Exact or `None`**: every query returns `Some` only when `first` and `last`
  are valid and map to one non-scratch file range; otherwise `None` (never a
  single-`loc` fallback).
- **Macro rule**: a list or element wholly inside one macro expansion maps to
  the invocation span (`CALL`); an element whose arguments come from a macro
  argument maps through the caller; a `,` supplied by a macro carries that
  macro expansion's location; tokens spanning incompatible macro boundaries
  return `None`.
- **Opt-in, zero cost when off**: enabled by `ParseOptions::clause_extents`,
  `FrontEndOptions::clause_extents`, or `-fkiln-clause-extents` (default
  `false`). When off, every parser/sema recording site is a single branch on
  `ClauseExtents::is_on()` with zero allocation and zero bytes in core AST
  nodes (`StmtNode` 16 B, `AttrNode` 16 B, `ExprNode` 20 B, `CtorInit` 16 B,
  `BaseSpec` 12 B — pinned by `clause_extents::tests::core_ast_nodes_do_not_grow`).

### 27.2 The five clause kinds

1. **Mem-initializer lists** (`MemInitListExtent`, `MemInitItemExtent`):
   - Keyed by constructor `DeclId` (following `definition` and
     `instantiated_from`) and `CtorInit::written_index` (or written order
     index in `PatternMemInits`).
   - `mem_init_colon_range(ctor)` gives `:`; `mem_init_range(ctor, idx)` /
     `mem_init_for_range(ctor, ci)` gives the full written initializer from
     its first token (nested-name-specifier, `typename`, `decltype`, splice,
     or identifier) through `)`, `}`, or pack `...`;
     `mem_init_comma_range(ctor, idx)` gives the following `,` (`None` for
     the last item).
   - Delegating constructors are recorded as written item 0; implicit
     `CtorInit`s (`!ci.is_written()`) return `None`.
   - Instantiated constructors keep their pattern's extents; when a pack
     mem-initializer (`Bs(args)...`) expands to `!= 1` items, an instantiated
     `MemInitListExtent` maps each expanded `written_index` back to its
     pattern item.

2. **Base-specifier lists** (`BaseClauseExtent`, `BaseItemExtent`):
   - Keyed by class definition `DeclId` (following `definition` and
     `instantiated_from`) and base-specifier index (`BaseSpec` order).
   - `base_colon_range(class)` gives `:`; `base_range(class, idx)` covers
     from the first token of the base-specifier (attributes, `virtual`,
     access specifier in either order, or base type) through the type's last
     token or pack `...`; `base_comma_range(class, idx)` gives the following
     `,` (`None` for the last base).
   - Instantiated classes keep their pattern's extents; when a pack base
     (`Bs...`) expands to `!= 1` bases, an instantiated `BaseClauseExtent`
     maps each expanded base index back to its pattern item.

3. **Template argument lists** (`TemplateArgListExtent`,
   `TemplateArgItemExtent`, `TemplateArgListId`):
   - Every `< ... >` parsed by `parse_template_arg_list_in` records
     `name_loc` (the token immediately preceding `<`), `langle`, `rangle`, and
     every written argument (`first`, `last`, `comma`; default arguments are
     omitted so out-of-range indices return `None`).
   - **Split `>>`**: `Parser::split_greater` records both halves of a split
     `>>` in `Ast::split_greaters`; `token_range_split` gives the inner `>`
     and outer `>` separate 1-byte `">"` ranges and ends the inner argument
     at the first `>`.
   - **Keys**:
     - `template_args_at_langle(langle)` — exact `<` token location.
     - `template_args_at_name(name_loc)` — matches `WrittenRef::span.lo` for
       the template-id's template name.
     - `template_args_of_expr(e)` — expressions with explicit template
       arguments (`DeclRefExpr`, `MemberExpr`, `UnresolvedLookupExpr`,
       `CXXDependentScopeMemberExpr`, `DependentScopeDeclRefExpr`,
       `ConceptSpecializationExpr`), including rebuilt expressions in template
       instantiations (via their recorded closing `>` `end_loc`, §21.4).
     - `template_args_of_decl(d)` — explicit and partial specializations and
       explicit instantiations of class, variable, and function templates
       (following `definition`, `first`, and `instantiated_from`).
     - `template_arg_list_ids()` — all recorded lists in parse order.
   - **Positions without a dedicated semantic key yet**: template-ids inside
     non-declaration type positions (`TypeLoc`s, e.g. `Box<int> x;`,
     `using A = Box<int>;`, base-specifiers, `sizeof(Box<int>)`) and concept
     type-constraints (`template<C<int> T>`, `C<int> auto x`) have no
     per-occurrence type-loc id in kiln's AST; clients reach them by
     `template_args_at_name(wref.span.lo)` (from `WrittenRefs`, §18),
     `template_args_at_langle`, or `template_arg_list_ids()`.

4. **Lambda capture lists** (`LambdaCaptureListExtent`,
   `LambdaCaptureItemExtent`):
   - Keyed by `LambdaId` and written capture index.
   - `lambda_lbracket_range`, `lambda_rbracket_range`, `lambda_default_range`,
     `lambda_default_comma_range`, `lambda_capture_range`, and
     `lambda_capture_comma_range` cover `[`, `]`, `=`/`&` + its `,`, and each
     explicitly written capture (`x`, `&x`, `this`, `*this`, `y = 1`,
     `&y = e`, `...xs`, `&...ys = e`) + its `,`.
   - Implicit captures have no entry (`lambda_capture_range` returns `None`).
   - Instantiated lambdas record an instantiated `LambdaCaptureListExtent`
     preserving the pattern's `[`, `]`, default, and per-capture pattern
     extents (including expanded pack captures `xs...` / `...ys = xs`).

5. **Attributes** (`AttrSpecifierExtent`, `AttrItemExtent`, `AttrSpecId`,
   `AttrSpecifierSyntax`, `AttrTarget`):
   - Records every parsed attribute-specifier (`Cxx11` `[[...]]`, `Gnu`
     `__attribute__((...))`, `Declspec` `__declspec(...)`, `Alignas`
     `alignas(...)`/`_Alignas(...)`), its whole extent (`first..last`), every
     written attribute item (`first` from scope if scoped or name/keyword to
     `last` through arguments/`...`, plus `,` inside the specifier), the kept
     `Option<AttrId>` (`None` when sema dropped the attribute, e.g. unknown or
     ignored attributes or P3394 annotations), and `target: AttrTarget`:
     - `AttrTarget::Decl(DeclId)` — declarations (leading, tag-key,
       class/enum trailing, declarator-id, trailing GNU, parameters,
       enumerators, namespaces, aliases, lambda call operators, and block
       `DeclStmt` entities).
     - `AttrTarget::Stmt(StmtId)` — statements (`AttributedStmt`, `LabelStmt`,
       `GCCAsmStmt`, and statements carrying dropped/unknown attributes).
     - `AttrTarget::Base(DeclId, u32)` — base-specifiers.
     - `AttrTarget::DeclaratorPart { decl, at }` — attributes on `*`, `&`,
       `&&`, member-pointer `*`, array `[...]`, and function `(...)` chunks,
       with `decl: Some(d)` when the declarator declares `d` (`None` in an
       abstract type-id).
     - `AttrTarget::Type(Loc)` / `AttrTarget::Unknown` — type-position or
       unbound/prohibited specifiers.
   - Queries: `attr_specifier_ids`, `attr_specifier_syntax`,
     `attr_specifier_target`, `attr_specifier_range`, `attr_item_count`,
     `attr_item_range`, `attr_item_comma_range`, `attr_item_id`, `attr_of_id`,
     `attr_specifiers_of_decl` (includes `DeclaratorPart`s belonging to `d`
     and follows `instantiated_from`), `attr_specifiers_of_stmt`,
     `attr_specifiers_of_base`.

### 27.3 Why punctuation is stored rather than lexed

Punctuation tokens (`:`, `,`, `<`, `>`, `[`, `]`) are stored as raw `Loc`s in
the opt-in table rather than re-lexed at view time because:
1. A `,`, `:`, `<`, `>`, `[`, or `]` expanded from a macro cannot be
   reconstructed by lexing the spelling file around the surrounding items.
2. Unknown/dropped attributes and empty/trailing commas inside `[[...]]` /
   `__attribute__((...))` have no `AttrNode` in `AttrArena`, so the parser
   must record them at parse time.
3. Recording raw `Loc`s directly in `Ast::clause_extents` keeps the cost
   strictly zero when off (vital for `bench/frontend/nested-template-ids.cpp`,
   which parses 256,000 nested `W<...>` template-ids in 0.74 MB).

### 27.4 Storage, carriage, and cost

- **PCH snapshots**: carried in `Ast::clause_extents` (`FORMAT_VERSION` 195,
  validated in `ClauseExtents::check_restored`). `-fkiln-clause-extents` is
  part of the PCH identity.
- **Module images**: carried in `bmi_image::clauses` (`IMAGE_VERSION` 107;
  five zero counts when built with `clause_extents` off). `-fkiln-clause-extents`
  keys the module cache separately.
- **Memory**:
  - Default (off): **+0.00%** on `bench/frontend/nested-template-ids`
    (0.74 MB accounted) and 0 bytes in `Ast::clause_extents` (`mem_row()`
    returns `None`).
  - On (`-fkiln-clause-extents`) on `#include <bits/stdc++.h>`
    (`-std=c++23 -fsyntax-only -fkiln-memory-report`): `clause_extents` holds
    32,019 entries = 1,631,140 B live (1,934,212 B reserved), +3.78% of the
    43.10 MB baseline live heap.
- **Tests**: `crates/kiln_parse/tests/clause_extents.rs` (all five kinds,
  templates and pack expansions, split `>>`, unknown/dropped attributes,
  macro clauses, specialization keys, and `clang++-19` removal checks for all
  five list kinds), `crates/kiln_driver/src/snap_tests.rs`
  (`snapshot_round_trip_clause_extents`), and
  `crates/kiln_driver/tests/front_end.rs`
  (`clause_extents_option_and_module_image`).


## 28. Expression side-effect query (WP-3708)

For tooling clients (requested by a tooling client — e.g. refactoring tools
deciding whether an expression may be duplicated, dropped, reordered, or
hoisted), kiln exposes a conservative side-effect query over a finished
`Ast`, without requiring a live `Sema`:

- `kiln_ast::side_effects::has_side_effects(ast: &Ast, e: ExprId) -> bool`
- Re-exported at the client entry point as
  `kiln_parse::has_side_effects(ast: &Ast, e: ExprId) -> bool`.

### 28.1 Contract

`has_side_effects(ast, e)` returns **`false` only if** evaluating `e`
(outside nested unevaluated operands and lambda bodies):

- **writes no object**: no assignment, compound assignment,
  increment/decrement, `va_arg`, atomic operation, or modifying call;
- **calls no function unless the call is visibly effect-free**:
  `__attribute__((const))`/`__attribute__((pure))` (not virtual unless
  devirtualized by a qualifier or `final` method/class), a trivial special
  member, or a builtin known to be pure (`CONST`/`PURE` builtins and
  `__builtin_is_constant_evaluated`);
- **cannot throw**: no `throw`, no `dynamic_cast` to a reference, no `new`
  (allocation counts as an effect too), no `delete`, no potentially-evaluated
  `typeid`, and no call that may throw (including `const`/`pure` functions
  explicitly declared `noexcept(false)` or with a dynamic exception
  specification);
- **reads no `volatile` object** (including through `LValueToRValue` and
  `LValueToRValueBitCast` / `__builtin_bit_cast`).

**`true` is always permitted.** The query is conservative, so any dependent,
erroneous, template-only, unlowered, statement-expression (`StmtExpr`), or
unknown node answers `true`. Macro expansions are not exempt. Constructors
and destructors of temporaries, default arguments and default member
initializers used by `e`, and lambda capture initializers all count.

### 28.2 Instantiated code and member qualifiers

- An expression inside a template instantiation answers for its instantiated
  types (e.g. a call to an instantiated member carrying
  `__attribute__((const))` or a trivial copy of `T = int` answers `false`).
- A `const`-qualified member function is **not** effect-free by itself (it
  may write `mutable` members or globals) and answers `true` unless it also
  carries `__attribute__((const))` or `__attribute__((pure))`.
- The uninstantiated template pattern answers `true` wherever an expression
  is dependent.

### 28.3 Relation to sema warnings and oven

- `Sema::has_possible_side_effects` (`crates/kiln_sema/src/side_effects.rs`)
  is a thin wrapper over
  `kiln_ast::side_effects::has_possible_side_effects_clang`, preserving
  clang's `Expr::HasSideEffects(IncludePossibleEffects=true)` warning
  behaviour for `-Wassume` and evaluated `typeid`. The narrower
  `Sema::has_side_effects` (`-Wunevaluated-expression`) is internal only.
- `kiln_oven`'s `compile/builtins.rs::has_side_effects` (for
  `__builtin_constant_p`) has a different contract (calls are evaluated by
  the constant evaluator rather than rejected up front) and stays separate.
- **Tests**: `crates/kiln_parse/tests/side_effects.rs`
  (`contract_table_core_expressions`, `template_pattern_and_instantiations`,
  `erroneous_expression_is_true`).

## 29. Semantic queries on the finished unit (WP-3851)

Three rules that used to be reachable only through a live `Sema` or the
code generator are answered on the finished `Ast`. Each is the one
implementation: sema, the constant evaluator and code generation call it,
so a tooling client gets the compiler's own answer. Re-exported from
`kiln_parse` (`associated_entities`, `AssocSet`, `visibility`,
`Visibility`, `VisibilityOptions`).

### 29.1 Is a variable declaration a definition ([basic.def]/2)

`Ast::is_var_definition(v) -> bool` (`crates/kiln_ast/src/var_def.rs`;
clang `VarDecl::isThisDeclarationADefinition`, a tentative definition
counting as one). Not a definition: a static data member declared in its
class unless `inline` (`constexpr` implies it; /2.4); an out-of-class
redeclaration without an initializer of a static data member defined in
its class with `constexpr` (/2.5, [depr.static.constexpr];
`Ast::redundant_constexpr_member_redecl`); an explicit specialization of a
static data member without an initializer ([temp.expl.spec]/14); `extern`,
or the declaration directly in a braceless `extern "C"` ([dcl.link]/8),
without an initializer, unless that declaration itself carries GNU
`selectany`. Everything else is, a C file-scope tentative definition (C
[6.9.2]/2) and a block-scope variable included; a declaration that is
not a variable is not. Helpers: `Ast::is_in_class_static`,
`Ast::is_static_local`, `Ast::is_function_local`.

The finished-unit answer is complete: every input is a declaration's own
specifiers, initializer, attributes and contexts.

### 29.2 Associated entities of a type ([basic.lookup.argdep]/3)

`kiln_ast::assoc::associated_entities(ast, t) -> AssocSet`: the associated
namespaces (primary contexts; inline namespaces and their enclosing
namespace per /3), classes and enumerations (first declarations) in
discovery order: a class, the class it is a member of, its direct and
indirect bases, a specialization's own template arguments (not a base's
or the enclosing class's); an enumeration and its class (/3.3); through
pointers, references, arrays, `_Atomic`, function types and member
pointers; a template template argument's namespace and class;
`std::meta::info` associates `std::meta` and `std::meta::operators`
(/3.1, P2996R13). The type recursion stops past depth
`MAX_ASSOC_DEPTH` (64). `add_type_associated(ast, t, out, depth, meta)`
adds to an existing set with a caller-supplied `std::meta` resolver.

Sema's argument-dependent lookup (`Sema::adl_associated_set`) calls the
same function after instantiating each associated class template
specialization that has no definition, then recomputes. What the
finished unit cannot answer:

- An associated class template specialization that was never
  instantiated (named only through a pointer or reference) has no
  definition, so its bases, and what they associate, are missing.
- `std::meta` is found through the unit's lookup tables (which include
  inline namespaces' members) but not through using-directives, which
  sema's qualified lookup follows.

### 29.3 Symbol visibility of a declaration

`kiln_ast::visibility::visibility(ast, d, &VisibilityOptions) ->
Visibility` (clang `NamedDecl::getVisibility`, `getLVForDecl`'s
visibility part). `VisibilityOptions` holds the command-line inputs:
`value` (`-fvisibility=`; hidden under `-fvisibility-ms-compat`), `ty`
(type visibility: `value`, default under `-fvisibility-ms-compat`),
`inlines_hidden` (`-fvisibility-inlines-hidden`) and `clang_compat` (from
22 a function template specialization takes its template's visibility).
A class, enumeration, alias or class template answers its type
visibility (that of its vtable, VTT and RTTI), anything else its value
visibility. A declaration of internal linkage (`Ast::linkage`) answers
default. The rule (attributes on the declaration, its pattern, its class
and enclosing namespaces, `#pragma GCC visibility`, template arguments,
static locals and local classes of inline functions) is spec/codegen.md
§8. `VisibilityQuery` keeps a memo for many questions.
`VisibilityQuery::lv(d) -> Lv` exposes the visibility and its
`explicit` flag. The flag says that the resulting visibility came from
an attribute or a pragma. It can be inherited through a class, namespace,
template argument or variable type. For example, with
`struct [[gnu::visibility("hidden")]] H {};`, the specializations
`tfn<H>` and `TS<H>` and the declaration `extern H hvar;` get
hidden visibility with `explicit = true`. For every declaration,
`lv(d).vis == visibility(d)`.
Internal linkage and inactive queries return default visibility with
`explicit = false`.

`lv` answers per declaration. A function first declared in
`namespace [[gnu::visibility("hidden")]] NA` gets `Hidden` with
`explicit = true`. Its redeclaration in a plain reopening of `NA`
gets `Default` with `explicit = false`. Codegen follows clang and
uses the latest declaration here. Query the declaration of interest.

`VisibilityQuery::namespace_explicit(d, VisKind) -> Option<Visibility>`
(WP-4168) exposes the explicit visibility declaration `d` inherits from
its enclosing namespace openings, sharing the exact same namespace walk as
`lv` / `value_lv` / `class_lv`. `VisKind::Value` consults `visibility`
attributes; `VisKind::Type` prefers `type_visibility` over `visibility`
on each opening. The innermost enclosing namespace opening carrying an
attribute of the requested kind wins, reopenings without an attribute do
not inherit an earlier opening's attribute, and `#pragma GCC visibility`
is suspended inside an opening with `visibility(...)` (and is never
attached to the namespace itself). Tooling clients can query this directly
without reimplementing the namespace context walk.

Code generation holds a query per module (`Cg::vis`). For a declaration
without a definition, it applies the computed visibility only when
`explicit` is true (`Cg::decl_visibility`). A client can use
`lv(d).vis` when `lv(d).explicit` is true and `Visibility::Default`
otherwise for the same choice. Codegen also makes a symbol of local
linkage default and decides `dso_local`.

Within a cycle (a closure type naming its own owner variable), the
answer may depend on which declaration was queried first, as in code
generation. Specializations with TU-local template arguments have
`Linkage::Internal` from `Ast::linkage` (§4.5, §29.4, WP-3899) and
answer `Visibility::Default`.

### 29.4 Linkage of specializations and TU-locality ([basic.link]/4, /15-16; WP-3899)

`Ast::formal_linkage(d)` (§4.5) computes the pure language-rule linkage of
[basic.link]/3-6 (used by reflection's `has_*_linkage` queries and sema's
redeclaration and module-exposure checks). `Ast::linkage(d)` (§4.5)
computes effective / symbol linkage (clang `NamedDecl::getLinkageInternal`),
weakening function and class template specializations and partial
specializations by their template, weakening all specializations by their
template arguments (recursively through compound types, packs, nested
specializations, template template arguments, pointer/reference/member-pointer/reflection/class-type
NTTPs and `TemplateParamObject`s, and closure types or local classes) —
while variable-template explicit specializations keep their own declared
linkage, instantiations take `static` from the matched pattern, and only
`[[clang::internal_linkage]]` on the pattern weakens — and weakening
non-`extern "C"` namespace-scope and class-member functions and variables
by their declared type, agreeing with `kiln_abi::mangle::is_internal_symbol`
and LLVM IR linkage for every emitted symbol with linkage. `Ast::is_tu_local(d) -> Option<bool>` (§4.5)
implements [basic.link]/15.1-15.4 and /16 bullet by bullet independently
of `Ast::linkage`, returning `None` when undecidable (cycles, unpopulated
`DataMemberSpec`, or dependent arguments). Both walks use cycle-safe
memoization that never permanently caches cycle-tainted intermediate
results.

### 29.5 Tests

`crates/kiln_parse/tests/unit_queries.rs`: `var_definition_basic_def`,
`var_definition_c_tentative`, `associated_entities_basic_lookup_argdep`,
`associated_entities_uninstantiated_specialization`,
`associated_entities_meta_info`, `visibility_default_hidden_class_member`
(default, `-fvisibility=hidden`, class against member attribute,
anonymous namespace, `-fvisibility-ms-compat`),
`visibility_namespace_explicit` (`VisibilityQuery::namespace_explicit`
across value/type visibility, reopenings, nested namespaces, and
`#pragma GCC visibility`),
`visibility_template_arguments`, `visibility_inlines_hidden`,
`linkage_specialization_tu_local_args`, `is_tu_local_queries`,
`is_tu_local_basic_link_15`, `linkage_reflection_args`;
`crates/kiln_codegen/tests/linkage_ir_sweep.rs` (symbol-by-symbol sweep
comparing `Ast::linkage`, `is_internal_symbol`, and LLVM IR linkage). That
the existing callers keep their behaviour is the corpus (the
`basic.lookup.argdep`, `basic.link/tu-local-specialization-linkage-ir.cpp`,
`basic.link/exposure-ttp-tu-local.cpp`, `class.static.data`,
`depr.static.constexpr`, `temp.expl.spec` and `tests/codegen/visibility_*`
tests). The constant evaluator's "declared here" note used a narrower copy
of §29.1 that took an in-class static data member with an initializer for
a definition:
`tests/conformance/expr.const/declared-here-static-member-definition.cpp`.
