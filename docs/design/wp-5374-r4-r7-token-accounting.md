# WP-5374 design review: replacing the R7 leaf walk

Based on reading the code at 1847616163; nothing was built or run, so every statement about behaviour below comes from reading
the code and must be confirmed by the twins in section 6.

## 1. Decision

The AST-leaf walk is the wrong shape for R7 and should be deleted, not
extended.

Reason (one sentence): a check is fail-closed by construction only when its
*universe* comes from a single choke point and anything it cannot classify
answers `MacroStateUnknown`; the walk enumerates its universe by hand and its
default is "leaf-free", so every enumeration mistake is a fail-open.

That is exactly what three rounds found. `scan_expr`
(`crates/kiln_ast/src/ns_macro_openings.rs:1688-1954`) lists ~60 kinds as
leaf-free (1881-1942), among them `BinaryOperator`, `CXXFoldExpr`,
`DesignatedInitExpr`, `UserDefinedLiteral`, `CXXOperatorCallExpr`,
`CXXRewrittenBinaryOperator`, `CoawaitExpr`. The data those kinds refer to
lives in side tables the walk never opens (`OperLookups.by_expr/by_stmt`,
`ColdExprData.designators`, `offsetof_designator`) or in declaration payload
slots that have no role table (all of F13's arms). Attributes are never
scanned. Fixing the four shapes would leave the same tail.

Replacement, two universes, both closed by default:

- **R7-tok (every reference written with an identifier token).** The
  preprocessor records every identifier token it delivers to the parser. For
  a macro-produced opening, every such token must be *accounted* by a closed
  list (a written-reference row, the name of a declaration that provably
  introduces a new entity, a keyword, a parser-marked syntax-only token).
  Anything else is `MacroStateUnknown`. No AST position is consulted, so
  there is no list of positions to get wrong: lambda captures, trailing
  requires, type-constraints, enum bases, bit-field widths, designators,
  `offsetof` members, friend types and whatever nobody has thought of yet are
  one case.
- **R7-node (references with no identifier token: operators, literal
  suffixes, token-less lookups).** A flat, location-filtered scan of the
  expression and statement arenas (no recursion, so no child can be
  forgotten), driven by the existing operand role tables plus a
  test-enforced classification of the expression/statement-keyed side
  tables. Every namespace-scope declaration operand of a node located in the
  opening must already be pinned from rows; otherwise `MacroStateUnknown`.

Failure direction after the change: an enumeration mistake in R7-tok is an
over-refusal, visible in the positive twins and in the LLVM real check. The
residual hand-reviewed surface is bounded and not recursive (section 7.6).

## 2. The four alternatives

**(a) Token/expansion coverage. Chosen for names. Implementable today.**
`Preprocessor::next_item_kept` (`crates/kiln_pp/src/preprocessor.rs:1649-1682`)
is the single point where a token leaves the preprocessor, and it already
calls `macro_history_name(t.span.lo, name)` for every macro-expanded
identifier token when macro history is on. `take_macro_history`
(`crates/kiln_pp/src/macro_history.rs:145`) then keeps only names that were
ever macro names, so the census exists and is thrown away. Keeping it is
about 40 lines. Reconstructing the parser-visible tokens after the fact from
`ExpansionInfo` entries was rejected: it is a second preprocessor (nested
arguments, scratch space, holes).
Limit: it cannot classify operator punctuators (`*`, `&`, `<`, `,`, `(` are
syntax far more often than operators; the parser would need marks at
hundreds of sites) and never sees a token-less reference. Hence R7-node.

**(b) Reuse what the recorder records as uncovered. Not available.**
`written_ref_coverage.rs` is row-based: `rows_covering`, `dropped` (rows
whose expansion location is unknown), `row_proved_other_decl`. Nothing in it
records "a reference without a row"; `Unrecorded` (`written_refs.rs:2249`) is
region-level (PCH prefix, module). Its existing checks stay as they are.

**(c) Sema's own resolution records. Rejected as the main mechanism, used in
one place.** A census at the lookup funnels has the wrong failure direction:
there are many funnels (`lookup_name_walk`, `lookup_qualified_walk`,
`lookup_using_target_walk`, `lookup_in_dn`, `lookup_in_written_namespace`,
`lookup_in_class_with`, `lookup_operator_name_walk`, ADL, and
`Ast::lookup_local` called from about 40 files), unqualified lookups carry no
location, and tentative parses, re-walks (`lmarks.suspend`) and redeclaration
matching add noise. A forgotten funnel fails open. What *is* usable is
functional resolution data that later compilation depends on:
`OperLookups` (written at `kiln_sema/src/overload/oper.rs:360`,
`coroutine.rs:1100/1142/1381`, `written_refs_tokenless.rs:467/491/560`; read
by `templ/subst/stmts.rs:228`), `TemplateTables.unresolved_found`,
`dependent_member_found`, redeclaration chains and specialization links.
R7-node and the declaration rule use exactly those.

**(d) Keep the walk, enforce exhaustiveness. Rejected.** An exhaustive match
forces a kind to be *listed*, not its operands to be *extracted*:
`BinaryOperator` was listed and extracted nothing. The role tables
(`roles.rs`: `EXPR_ROLES`, `STMT_ROLES`, `TYPE_ROLES`, `ATTR_ROLES`) would
close expression/statement/type words, but declaration payloads, template
tables and cold maps have no roles, and that is where F13's arms live. The
tail stays on the fail-open side.

Tail summary: (a) none for names (default Unknown); (b) n/a; (c) fail-open
tail; (d) fail-open tail; R7-node: a bounded classification table closed by
tests against `COLD_MAPS` and the role tables.

## 3. Spec text

### 3.1 New R7 (replaces R7 in design 4.2 and `spec/ast.md:1284-1293`)

> - **R7 (fail closed).** The query answers `MacroStateUnknown` unless every
>   one of R7.1 to R7.5 holds for every macro-produced opening `o` it
>   reports. "Pinnable" means: a declaration of `ns` (R4's scope) with a
>   declaration outside the macro openings.
>   - **R7.1 (evidence).** Written-reference recording and layout/expansion
>     evidence are complete for `o` (as before), and the *token census* of
>     the translation unit is present and contains `o`'s `namespace` keyword
>     token. The token census is the sequence of identifier tokens the
>     preprocessor delivered to the parser, in delivery order, each with its
>     token location and symbol, minus the tokens the parser's keyword table
>     maps to a keyword other than `operator` or to an alternative operator
>     token. The census slice of `o` is the census tokens from `o`'s
>     `namespace` keyword up to its closing brace.
>   - **R7.2 (every identifier token is accounted).** Every token `t` of
>     `o`'s census slice is one of:
>     (a) the name token of a written-reference row in `o`: the first census
>     token inside the row's `range` (a row accounts for that one token; any
>     other identifier token inside its range needs its own accounting);
>     (b) the name token of a declaration `D` lexically in `o`
>     (`D`'s location is `t` and `D`'s name is `t`'s symbol or `t` is
>     `operator`), where `D` is not an instantiation and one of: `D` is a
>     namespace definition; or `D` introduces a new entity (it is the first
>     declaration of its entity, is not a specialization, is declared in its
>     lexical context, and is not a friend declaration or a block-scope
>     function or `extern` declaration); or R2/R3 produced `D`'s pin or
>     proved that the entity `D` redeclares or specializes is not pinnable;
>     or `D` is a using-declaration whose nested-name-specifier is dependent
>     (it names a member of a dependent class and no namespace member);
>     (c) a token the parser consumed as syntax that denotes no declaration
>     (an attribute's scope or name, `final`, `override`) and marked as such
>     when it consumed it.
>     A using-declaration with a non-dependent qualifier, a using-directive,
>     a using-enum-declaration, a deduction guide, a friend declaration and a
>     block-scope function or `extern` declaration never account for their
>     own name token under (b): it needs a row.
>   - **R7.3 (rows are resolved).** A row in `o` with neither an entity nor a
>     found set is accepted only when it is flagged dependent (R7.5), is a
>     built-in operator row, or has a role that names no namespace member
>     (label).
>   - **R7.4 (references without an identifier token).** For every
>     expression or statement node whose location lies in `o`, every
>     declaration operand of the node (its operand words and its side-table
>     entries, the definition-context candidate sets of dependent operators,
>     range-`for` statements and coroutine bodies included) that denotes a
>     namespace-scope declaration, canonicalized as R4 canonicalizes row
>     entities, and is pinnable, is pinned by rows of `o`: when the node's
>     location is spelled in a macro replacement list, by a `NamedByBody`,
>     `Specializes` or `Redeclares` pin; otherwise by a row of `o` whose
>     token lies inside the node's source extent. A node without a valid
>     location that has such an operand fails every opening of `ns`.
>   - **R7.5 (dependent names).** A row flagged dependent pins every
>     pinnable candidate of its definition-context found set (unqualified
>     lookup at the template definition: unqualified call names, operators,
>     fold operators, range-`for` and coroutine operator sets) and every
>     pinnable entity of its per-specialization rows, as `NamedByBody` or
>     `NamedByArgument` by the token's origin. A dependent construct whose
>     functional candidate set holds a pinnable declaration without such a
>     row fails by R7.4. A name whose lookup is postponed to instantiation in
>     a class (a member of a dependent type, a name qualified by a dependent
>     nested-name-specifier) names no namespace member and pins nothing; the
>     non-dependent components of its qualifier are ordinary references.
>   - **Scope.** R7 covers lookups performed from `o`'s lexical position.
>     Argument-dependent lookup at instantiation, and the lookups the
>     language defines as argument-dependent only (`begin`/`end` of a
>     range-`for`, `get` of a structured binding), do not depend on where
>     `o` is and are governed by the session's per-instantiation checks for
>     macro and file text alike; when their results are recorded as rows of
>     `o` they pin like any row.
>   - **Stability.** Removing any single written-reference row never turns
>     one `Ok` answer into a different `Ok` answer (compared as the set of
>     `(decl, why)` for body-origin pins and `(decl, why, at)` for
>     `NamedByArgument` pins): the answer is unchanged or
>     `MacroStateUnknown`.

Resolved overloaded names pin only the selected entity (unchanged): removing
an unselected candidate cannot change the selection.

### 3.2 Answer to the dependent `a + b` question

Pin every pinnable candidate of the definition-context found set
(`NamedByBody`/`NamedByArgument` by where the operator token is spelled). Do
not refuse. Refuse only when the functional candidate set
(`OperLookups.of(e)`) holds a pinnable candidate and no dependent `Operator`
row carries it. Candidates reached only by ADL at instantiation are outside
R7 (Scope paragraph): they depend on the argument types' namespaces, equally
for file text, and the session already has to check them there.

## 4. Code plan

All paths under `crates/`.

### 4.1 Census (kiln_pp, kiln_source, kiln_parse): about +150 lines

1. `kiln_source/src/macro_history.rs`: new field
   `MacroHistory.delivered: Vec<(Loc, Symbol)>`.
2. `kiln_pp/src/macro_history.rs`: `Recorder.delivered`; moved out unchanged
   by `take_macro_history` (no retain, no sort, no dedup).
   `kiln_pp/src/preprocessor.rs` `next_item_kept`: when
   `macro_history.is_some()`, push `(t.span.lo, name)` for **every**
   `TokKind::Identifier` token, file or macro. Keep the existing
   `macro_history_name` call and its other call sites (`preprocessor.rs:2056,
   2105`, `expand.rs:880, 1179`) untouched: PP2 uses them and they include
   names that are never delivered.
3. `kiln_parse/src/lib.rs:851-855`: before the parser's `Keywords` table is
   dropped, filter `delivered`: remove a token when `Keywords::get(sym)` is a
   keyword other than `Kw::Operator`, or when the parser treats the symbol as
   an alternative operator token (use the parser's own predicate and option,
   `keywords.rs:620`). Use the table as it is **at the end of the parse**.
   The table may only shrink during a parse (`remove`, `revert_trait`), so a
   reverted keyword is treated as an identifier: safe direction. Add a test
   or debug assertion for "only shrinks".
4. `kiln_ast/src/written_refs.rs`: `WrittenRefs::note_syntax_token(loc)`
   (no-op when recording is off). Parser call sites: virt-specifiers
   (`kiln_parse/src/class.rs:2747-2749`, `decl.rs:2902`, `decl.rs:7168-7170`)
   and attribute scope/name tokens in `kiln_parse/src/attr.rs`. Rule for the
   implementer: a mark is allowed only for a token that denotes no
   declaration. A written name that denotes a declaration gets a row; if the
   recorder has a gap there the answer stays `MacroStateUnknown`.

### 4.2 Layout (kiln_ast/src/written_refs_ns_layout.rs): about +100 lines

- `finish_ns_layout`: after `macro_openings` is known, cut `delivered` down
  to the census slices of the macro openings (binary search by
  `TuLocOrder::cmp_in_tu`; delivery order is TU order) and store them, with
  the syntax marks inside those slices, in `NsLayout`. Free the rest.
  No census, or an opening whose `namespace` keyword location is not in the
  census (PCH prefix, module import, tests passing `macros: None`) means
  `MacroStateUnknown` for that opening.
- F12 fix in `detect_macro_opening` (743-802), section 5.

### 4.3 Query (kiln_ast/src/ns_macro_openings.rs)

Delete (about 1,150 lines of code, plus the unit test
`ns_macro_openings_r7_walks_all_stmt_expr_type_decl_arms`, about 560 lines):
`collect_decl_template_leaves`, `scan_template_param_list`,
`collect_decl_semantic_leaves`, `scan_profile`, `scan_expr_operand`,
`scan_type`, `scan_template_name`, `scan_nns`, `scan_template_arg`,
`scan_args`, `scan_stmt`, `scan_lambda`, `scan_expr`,
`spec_written_args_for_decl`, and the leaf-walk half of
`collect_reference_pins_and_verify_r7` (267-357).

Keep: `ns_macro_openings`, `analyze_macro_opening` (R1-R3),
`collect_opening_decls`, `collect_nested_namespaces`,
`collect_lexical_nested_openings`, `has_ancestor_in`, `specializes_primary`,
`outermost_ns_primary_template`, `redeclares_target`,
`enclosing_ns_member_in_scope`, `is_local_or_param`,
`decl_lexically_in_any`, `has_decl_outside_macro_openings`,
`member_pin_loc`, `collect_opening_rows`, `row_proved_outside_opening`,
`mark_qualifier_chain`, the row half of
`collect_reference_pins_and_verify_r7`, and the canonicalizers
(`canon_r7_entity`, `record_alias_target_entities`,
`record_covered_entity`), which R7.4 reuses so both sides canonicalize
alike.

Add (about 750 lines):

| function | lines | what |
|---|---|---|
| `row_pins` (from the kept row half) | 90 | R4 + R7.3 + R7.5: entities, found sets, per-specialization rows; returns pins and, per row, its entity set |
| `account_tokens` | 180 | R7.2 over the census slice; first-identifier rule for (a); returns the first unaccounted token |
| `decl_name_index` + `classify_decl_kind` | 170 | one flat pass over the declaration arena: location -> declarations for census locations; `classify_decl_kind` is a `match` on `DeclKind` with **no wildcard arm** returning `Introduces`, `DependentMember`, `Refers` or `NoName` |
| `scan_nodes` + `SIDE_CLASSES` | 260 | R7.4: flat pass over expression and statement arenas, location filter, operands from `expr_roles`/`stmt_roles`, side tables by `SIDE_CLASSES` |
| `ns_macro_openings_dropping`, `ns_macro_openings_unaccounted` (`#[doc(hidden)]`) | 50 | test hooks, section 6 |

`SIDE_CLASSES` is a table with one entry per expression- or statement-keyed
row of `COLD_MAPS` (`roles.rs:1222-1332`, about 30 rows) and per distinct
`Role::Side` string of `EXPR_ROLES`/`STMT_ROLES` (about 22), each either
`Decls(extract)` or `NoNsDecl("reason")`. A unit test fails when a
`COLD_MAPS` row or `Side` string has no entry. Expected `Decls` entries:
`OperLookups.by_expr`, `OperLookups.by_stmt`, `unresolved_found`,
`dependent_member_found`, `dependent_using_owner`, `size_of_pack_origin`,
`member_overload`, `member_extra`, `declref_extras`, `union_field`,
`news` (allocation functions); the implementer confirms each against the
struct. Expressions referenced from side records are arena nodes themselves
and need no following.

Location filter for both flat passes: one helper `loc_in_opening(loc)`
(expansion location inside the opening's site range, `cmp_in_tu` against the
boundary tokens for nodes in a boundary invocation). The passes run once per
query for all openings together.

### 4.4 Spec and docs: about 70 lines

`spec/ast.md` R7 (section 3.1), the census in the preprocessor/layout text
next to PP1, the syntax-mark contract in section 18, design 4.2/4.4.

### 4.5 Size

About +1,000 product lines, -1,150 product lines; tests about +800, -560.
Crates touched: kiln_pp, kiln_source, kiln_parse, kiln_ast, spec.

## 5. F11, F12, F14

**F12 (spelling regression).** `detect_macro_opening`'s end-only branch
takes the closing brace without looking at the other tokens. PP1
(`spec/ast.md:1238-1248`) asks for a body token of the opening, name first,
falling back from a `##`-pasted name to the keyword or brace. The end-only
branch also covers an opening that *starts exactly at the start* of the
invocation and ends strictly inside it (`#define BOTH(b) namespace N { b }
struct Tail {};`), where name, keyword and brace all belong to the same
invocation. Fix: one path for both cases,

```rust
let boundary_site =
    if starts_in_macro { sm.expansion_loc(full.lo) } else { sm.expansion_loc(full.hi) };
let chosen = pick_from(&all_tokens, boundary_site).or_else(|| {
    all_tokens.into_iter().flatten()
        .find(|&tok| tok.is_macro() && sm.expansion_loc(tok) == boundary_site)
})?;
```

`all_tokens` is already ordered name, keyword, `{`, `}`. When only the
closing brace belongs to the end invocation the result is the brace, as now.

**F14 (dependent using-declaration).** Stop refusing
`UnresolvedUsingValue`/`UnresolvedUsingTypename`/`UnresolvedUsingIfExists`.
`using B::mf;` with dependent `B` names a member of a dependent class and no
namespace member: R7.2(b) last case accounts the `mf` token, `B` is an
ordinary reference (a row to the template parameter), the class is reported
as a member, no pin. `using Base<T>::mf;` with `ns::Base` outside the
openings pins `Base` through the qualifier's own row. `UsingPack` exists
only in instantiations and is skipped as an instantiation.

**F11 (clippy).** If the failing test is the deleted walk test it goes away;
otherwise fix it. Run clippy over the kiln_ast test targets before submit.

## 6. Twins

### 6.1 The sweep (the proof harness)

`ns_macro_openings_dropping(ast, ns, skip: &[WrittenRefId])` runs the query
with the given rows treated as absent everywhere (R4 pins, R7.2(a), R7.4,
coverage results). Test helper `assert_row_drop_stable(ast, ns)`: take the
baseline answer, then for every row of every reported opening assert that
dropping it gives `Err(MacroStateUnknown)` or the baseline answer (equality
as in the Stability paragraph), and that at least one row was swept. This is
the reviewer's mutation, run for every row instead of four.
`ns_macro_openings_unaccounted(ast, ns) -> Option<(Loc, Symbol)>` returns the
first unaccounted token, so a twin that expects Unknown can assert *which*
token caused it.

Every driver twin below runs under compat 19 and 22, asserts its baseline,
and runs the sweep. "drop X" means: the sweep step for that row must be
Unknown.

### 6.2 Reviewer shapes

| twin | source in a macro-produced opening of `ns` | baseline | drop |
|---|---|---|---|
| S1 | `template<class T> T addt(T a, T b) { return a + b; }`, `ns::operator+` outside | Ok, pin `operator+` NamedByBody | `+` row: Unknown (R7.4 via `OperLookups.by_expr`) |
| S1b | same, no `operator+` in `ns` | Ok, no pin | stable |
| S1c | same, `+` supplied by a macro argument | Ok, pin NamedByArgument at the file token | Unknown |
| S2 | `template<class... T> auto sum(T... t) { return (gf() + ... + t); }` | Ok, pins `operator+` and `gf` | `gf` row: Unknown; both fold rows dropped together: Unknown; one fold row: stable |
| S3 | `struct Host { template<class T> friend struct Trait; };`, `ns::Trait` outside | Ok, pin `Trait` | Unknown (a friend never accounts for its own name) |
| S4a | `S s = { .m = 1 };` | Ok, pin `S` | `.m` row: Unknown; `S` row: Unknown |
| S4b | `__builtin_offsetof(S, m)` | Ok, pin `S` | `m` row: Unknown; `S` row: Unknown |

### 6.3 F13 positions

One source, `P1` to `P15`, each position naming a *different* entity of `ns`
declared outside the openings, so the baseline pin set proves each was seen
and the sweep proves each row is load-bearing: lambda init-capture
initializer, trailing requires-clause, type-constraint in a template
parameter, constrained `auto`, `typeof` operand, template template parameter
list, default template argument, constructor-initializer base, friend type,
enum base, bit-field width, `noexcept(expr)`, unresolved call candidates
(`nsf(t)` dependent), default function argument, partial-specialization
parameter. Baseline: Ok with 15 pins. Drop: each of the 15 rows gives
Unknown, and `ns_macro_openings_unaccounted` names that token.
The INVALID-declaration return stays a kiln_ast unit test: an invalid
declaration lexically in the opening gives Unknown.

### 6.4 Class and boundary twins

| twin | source | expected |
|---|---|---|
| D1 | `using ns_inner::x;`, `using namespace ns_inner;`, `using enum E;`, a deduction guide, block-scope `int nsfunc();` and `extern int nsvar;` | Ok with the pins; dropping each name's row: Unknown (mutant: flip the kind to `Introduces`) |
| D2 | `operator+(a, b)` called by name, `&operator+` | Ok, pin; drop: Unknown (mutant: filter the `operator` keyword) |
| D3 | `1_km` with `ns::operator""_km` outside | Ok, pin; drop: Unknown |
| D4 | range-`for` over a type whose `!=`/`++`/`*` are `ns` free functions; a dependent range-`for`; `co_await` with `ns::operator co_await` | Ok, pins; drop: Unknown |
| D5 | rewritten `a != b` with `ns::operator==` | Ok, pin; drop: Unknown |
| D6 | entity named in an argument and in the body | both pins; dropping the body row: Unknown |
| D7 | out-of-line `void X::f() {}`, explicit specialization, redeclaration `struct Fwd;` | R2/R3 pins; dropping their declarator rows: stable |
| N1 | `struct S final : B { void f() override; };`, `[[nodiscard]] int f();`, `__attribute__((unused)) int v;` | Ok (no over-refusal) |
| N2 | locals, parameters, labels, structured bindings, enumerators, lambda `[x, &y, this]` | Ok, no pins |
| N3 | file-text body between an opening macro and a closing macro, with `#if`/`#include` lines inside | same answer as the same body in a replacement list |
| F14a | `template<class B> struct DB : B { using B::mf; };` | Ok, `DB` a member, no pin |
| F14b | `template<class T> struct D2 : Base<T> { using Base<T>::mf; };`, `ns::Base` outside | Ok, pin `Base`; drop `Base` row: Unknown |
| F12a | `#define BOTH(b) namespace N { b } struct Tail {};` | `spelled` is the name `N` in the `#define` |
| F12b | same with a `##`-pasted name | `spelled` is the `namespace` keyword |
| F12c | file `namespace N {` closed by a macro | `spelled` is the `}` |

### 6.5 Unit tests (kiln_ast, kiln_pp, kiln_parse)

No census: Unknown. Opening keyword missing from the census: Unknown. A
token with no row and no declaration: Unknown and reported by the hook. A
row whose range contains a second identifier token does not account it.
`SIDE_CLASSES` covers `COLD_MAPS` and the `Side` strings. Census: every
delivered identifier appears once, in order, for file tokens, macro body
tokens, macro arguments and paste results; tokens under a false `#if` do
not appear. Keyword filter keeps `operator`; keyword table only shrinks.

### 6.6 Existing coverage

Design 4.4 twins A1-A8, B1-B9, C1-C8 unchanged and green. Real check
unchanged: LLVM 19 `YAMLTraits.h` 4 openings, 8 pins, Ok; `ELFYAML.h` 52
openings, 104 members, 56 pins, Ok. Add the sweep over the real check on a
sample (for example every 17th row) so its run time stays bounded.

## 7. Risks

1. **Over-refusal tail (main risk).** The first run of the real check and of
   N1-N3 will probably show unaccounted token classes: attribute arguments,
   syntax-only identifiers nobody listed, and the recorder gaps that
   `spec/ast.md` section 18.8.1 enumerates. Each one is a small fix in the
   safe direction and the `unaccounted` hook names the token. The LLVM
   macros hold no attributes, no `#`/`##`, no template bodies, so the real
   check should pass early. Stop rule: if making the real check pass needs
   recorder changes at more than about three sites, report instead of
   widening the package.
2. **Node location conventions (R7.4).** A fold's node location is its `(`
   while its rows sit on the operator tokens
   (`kiln_sema/src/written_refs_oper.rs:674`); literal and subscript nodes
   may differ too. The rule therefore matches by origin class and source
   extent, not by equal location. A mismatch over-refuses; D3-D5 show it.
3. **Nodes without a valid location.** R7.4 fails the whole query when a
   location-less node has a pinnable operand. If synthesized bodies
   (defaulted comparisons) produce such nodes, the fix is to give them the
   location of the declaration that caused them, not to skip them.
4. **Instantiated nodes share pattern locations.** An instantiation of a
   template in the opening that reaches an `ns` function by ADL only, with no
   per-specialization row, answers Unknown. Safe, but stricter than the
   Scope paragraph requires.
5. **Memory and time.** The census costs 8 bytes per identifier token of
   the translation unit, transiently, only when macro history is on, freed
   in `finish_ns_layout`. The flat passes are O(declarations + expressions +
   statements) per query. The implementer reports peak memory and query time
   on the real check; if either matters, gate the census in the preprocessor
   or cache the "located in a macro opening" index in `NsLayout`.
6. **Residual hand-reviewed surface (fail-open if wrong).** (i)
   `classify_decl_kind`, about 60 kinds, compiler-exhaustive, D1/D7 as
   mutant twins; (ii) `SIDE_CLASSES`, about 50 one-line entries,
   test-exhaustive; (iii) the assumption that the keyword table only
   shrinks; (iv) redeclaration and specialization links of non-friend
   namespace- and class-scope declarations, which code generation already
   depends on; (v) a row that exists but names the wrong entity for a *type*
   name (types have no located arena to cross-check; expression names are
   cross-checked by R7.4). All five are finite and none is a recursive walk.
7. **Synthetic unit tests.** Tests that call `finish_ns_layout(.., None)`
   and expect Ok must now supply a census; add one builder helper.
8. **Syntax marks are a recorder too.** A wrong mark on a token that does
   denote a declaration would fail open. Keep the call sites to the two
   kinds named in 4.1(4) and review each one.
