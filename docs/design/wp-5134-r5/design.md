# WP-5134 r5: pattern friend forward link as a side relation

## 1. Decision: the forward link becomes a side relation; the backward link stays

The forward link ("a later declaration joins the first-declaration friend") must stop
being a redeclaration-group join. It becomes a side relation of the arena that only
identity readers consult, plus one new identity query, `Ast::entity_key`.
The backward link (`Ast::link_pattern_friend`: a pattern friend that redeclares an
existing entity is attached off that entity's chain) stays as the previous implementation
has it: it has no open finding, and 15 backward-link shapes plus 1440 conformance tests
answer exactly as main.

The scope of the change is small: the reference patch (`probe.diff`) is 105 inserted and
57 deleted lines over 10 files, most of it tests. Sema's joining rule (who is linked to
whom, the class side table, module attachment, the image sections) does not change at all.

### Why B and not A

The previous implementation's `Ast::link_after_pattern_friend(d, f)` moves the later
declaration `d` into the friend's group: `first(d) == f`, `d` loses its `is_first` bit,
`prev(d)` stays `None`, the group's latest/definition become `d`'s, and a class's record
type is moved to the friend. `Ast::first` is the carrier of every per-entity property in
kiln, read at about 2,200 call sites (kiln_sema 1445, kiln_ast 333, kiln_codegen 213,
kiln_abi 203, kiln_driver 48, kiln_oven 40, kiln_parse 11). Two usage patterns exist:

- (a) same-entity comparison, `first(a) == first(b)`: stays consistent under the join;
- (b) property carrier, `prop(first(d))`: every one of these now reads the *friend*
  (declared in a class, `FriendKind::Undeclared`, no storage class, no linkage
  specification, owned/exported like its class, no contracts, no attributes of `d`).

Two defects found earlier are instances of (b): a lost `static` / `extern "C"` linkage on
the later declaration, and an inherited module export of the friend. The audit found four
more: a reject-valid in contracts, an accepts-invalid in the C-language-linkage conflict
table, a lost `-Wundefined-internal`, and an `extern "C"` block whose definition is
emitted as `@_Z5freshi` while its caller references an undefined `@fresh`
(section 4). Representation A would have to find and redirect every (b) reader, now and
for every reader written later; a missed one is wrong code or accepts-invalid.

B rests on one invariant instead of on an audit:

> **P.** The feature never changes what `first`, `prev`, `latest`, `definition`,
> `redecls_of`, the `is_first` bit or the type of a declaration *outside* a templated
> class's pattern answer. A friend that keys an entity is alone in the group it was
> created with; a friend linked off a chain is never visited from that chain.

Under P every semantic reader gets main's answer by construction, whether or not anyone
listed it. The identity readers are a short, closed set (section 3, bottom). The failure
modes are asymmetric: under B a missed identity reader answers two keys, which is main's
behaviour today and what WP-5145 already accepts for function templates; under A a missed
semantic reader miscompiles. B is therefore the design whose correctness does not depend
on finding every reader.

The price of B: `Ast::first` no longer answers the identity question for the forward
case. Clients that key entities use `Ast::entity_key` instead of `Ast::first`.

## 2. The new representation

- `ColdDeclData::pattern_friend_key: ColdMap<DeclId, DeclId>`: first declaration outside
  the patterns (at pattern level: the function, or the class template's pattern record)
  -> the friend that keys its entity (same level). `ColdDeclData::pattern_friend_keyed`
  is the inverse. Both are 1:1, insert-only, in the arena (so a PCH snapshot carries
  them; the AST never rolls back, and no journal entry is needed because no group moves).
- `Ast::link_after_pattern_friend(d, f) -> bool`: same signature, same callers, same
  refusal conditions as the previous implementation, except that `d` need only be the
  *first* declaration of its group (not alone in it). It inserts the two map rows and
  touches nothing else: no `push_redecl`, `set_definition`, `relink_redecl`,
  `unmark_first`, `set_ty`.
- `Ast::entity_key(d) -> DeclId` (new, O(1)): `first(d)`, or the friend that keys
  `first(d)`; kind-preserving like `first` (a template answers a template, a pattern or
  a non-template the declaration itself). Returns `first(d)` at once while the map is
  empty. It composes with the backward link: a pattern friend linked off a chain has
  `first` = that chain's head, whose key is looked up the same way.
- `Ast::pattern_friend_first(d)` (existing name, now read from the map) and
  `Ast::pattern_friend_declared(f)` (new, the inverse).
- `Ast::is_pattern_friend_link(d)`: body unchanged; it now holds only for friends linked
  off a chain (a keying friend is alone in its group, so it answers false).
- `Ast::friend_entity`: its `entity` closure uses `entity_key`.
- Written references: only the three *declarative-name* producers use `entity_key`
  (`note_declarator_ref` in kiln_parse/src/written_refs.rs; two tag sites in
  kiln_parse/src/decl.rs), so the later declaration still gets its `redecl` /
  `elaborated` row naming the friend. Use rows are untouched and equal main's.
- Module image: no format change. The writer already asks `pattern_friend_first(d)` and
  the importer already calls `link_after_pattern_friend(d, f)` per
  `pattern_friend_firsts` row; both now go through the map. The later declaration's
  record is an ordinary first declaration (`prev == NONE` still validates).
- PCH snapshot: the schema hash changes (two more cold maps).

## 3. Audit: consumers of `Ast::first` and of what the join changed

Counts are `.first(` call sites. The "previous behaviour" column describes the
previous implementation, shown by a concrete shape where one is named and otherwise
classified from the code. "After the fix" is, for every semantic row, main's answer by
invariant P; the shapes named were checked and confirm it.

| consumer (crate/module: sites) | class | previous behaviour | after the fix |
|---|---|---|---|
| kiln_ast linkage (18): `internal_by_storage`, `formal_linkage_depth`, `linkage`, `decl_linkage`, `is_extern_c`, `c_language_linkage_entity_has_default_arg` | semantic | WRONG CODE: `static` and `extern "C"` of the later declaration lost; an unused `static` definition is emitted externally | main (checked on `static`, `extern "C"`, namespace and variable forms, a two-TU link, PCH snapshot/replay and module kinds 1/2) |
| kiln_abi mangle (77), emission (11), odr/odr_def (43); kiln_codegen module (48), global_init, multiversion, debuginfo (26) | semantic | follows linkage: `@_Z5freshi` external instead of `@_ZL5freshi` / `@fresh`; a definition `@_Z5freshi` plus a call to undefined `@fresh` | main |
| kiln_ast modules (3) `entity_is_exported`; kiln_sema modules (27), bmi_image (123), bmi_ast (8): owner, export, attachment of the first declaration | semantic | ACCEPTS-INVALID: function, class, TU-scope and non-templated-class-friend forms, module kinds 1 and 2, compat 19/22 | main: all four rejected with main's diagnostics; reverse, both-exported and ADL forms accepted |
| kiln_sema contracts (4): first-declaration rule of [dcl.contract.func] | semantic | REJECT-VALID: "declaration adds function contract specifiers to 'fresh'" on `void fresh(int x) pre(x > 0);` after the friend | main (compiles) |
| kiln_sema extern_c (5), kind_conflict (5), c_decl (5): C-language-linkage conflict table | semantic | ACCEPTS-INVALID: `extern "C" void fresh(int) {}` then `namespace q { extern "C" int fresh; }` loses "redefinition of 'fresh' as different kind of symbol" | main (error) |
| kiln_sema unused_file_scope (3), undefined_used (1); kiln_driver used_undefined (1) | semantic | `-Wundefined-internal` lost | main (warning back) |
| kiln_sema decl (88): redeclaration merging, storage-class and first-declaration rules, default arguments, deleted, inline/constexpr | semantic | default arguments, deleted, inline, constexpr, noreturn, attributes match main; storage class and language linkage do not | main |
| kiln_sema templ (259), written_specs (21); kiln_ast templates (25): template keys, `spec_info(..).template`, the pattern a specialization is made from | semantic | specializations of the class template are keyed on and made from the *friend's* template, a level deeper; a special case in `ttarg.rs` (template template arguments) was needed to hide it | main; the `ttarg.rs` special case is removed |
| kiln_sema class (205), layout (7); kiln_abi layout (27), vtable (26), irtype (10); kiln_codegen class (23), vtable (42): `Record(first)` | semantic | record type moved to the friend's pattern record (`set_ty`); no difference found in visibility, abi_tag, final, deprecated class shapes | main: types are untouched |
| kiln_ast visibility (10): `explicit_vis`, `ns_lv`, `member_lv`, `parent_ctx` | semantic | no difference found, but reads the friend | main |
| kiln_ast ns_lookup* (104), assoc (40), lookup (8), exact_map (10); kiln_sema lookup (26), overload (50), using (16), shadow (10), template_id_typo (9) | semantic, mostly comparisons | consistent (comparisons); lookup results equal main (ADL, using/alias checked) | main |
| kiln_sema except (8) | semantic | two patches of the previous implementation add the off-chain friend to `redecls_of(f)` | unchanged: those serve the backward link and stay |
| kiln_sema meta (52); kiln_oven (40): reflection and constant-evaluation identity and properties | semantic | not exercised (no `<meta>` in the checking environment); property queries would read the friend like linkage does | main by P |
| kiln_driver requal (34), using_directive_openings (7); kiln_ast ns_rename (7), ns_placement: lookup-meaning queries for tooling | semantic (they answer what lookup and the namespace layout mean) | read the friend's context (declared in the class) for the joined chain; not exercised | main by P |
| kiln_sema new_delete (10), lambda (15), performer (15), expr (8); kiln_codegen new_delete, tls, lambda, module_init; kiln_abi call | semantic | not reachable through a pattern friend's entity in the checked shapes | main by P |
| kiln_ast dump (19), kiln_abi dump (7) | neutral | prints the friend as first | main |
| redeclaration structure itself: `prev`, `redecls_of`, `latest`, `definition`, `is_first` | semantic | `prev(d) == None` with `first(d) != d` (breaks the acyclic-`prev` invariant of §4.4: following `prev` no longer ends at `first`); `definition(friend)` is the namespace definition; `is_first` fast path lost | main: `(first, prev)` of the later declaration is `(itself, None)` |
| PCH snapshot, module image (records, `template_prev`) | carry | special record forms for the joined declaration | records as main; only the side rows are extra |
| **identity:** `Ast::friend_entity` (friend_form 1) | identity | one key via `first` | one key via `entity_key` |
| **identity:** declarative-name rows: kiln_parse written_refs `note_declarator_ref`, decl.rs two tag sites | identity | `redecl` / `elaborated` row names the friend via `first` | same rows via `entity_key` |
| written-reference use rows and their keys: kiln_sema written_keys (229), written_refs (102), written_refs_tokenless (36), written_refs_oper (9); kiln_ast written_refs (8) | internal comparisons; a row holds a declaration, not a key | a class template use row names the friend (through `first(template)`); function use rows name the selected declaration as on main | exactly main's rows; a client maps a row's declaration with `Ast::entity_key`. Three `template` rows of the `pattern-friend-joins.refs` golden change target; the written-reference verifier (keys on) is clean on 202 runs |
| **identity:** image writer `pattern_friend_firsts`, importer | identity | from the group shape | from the map; format unchanged |
| **identity:** test key helpers (pattern_friend_identity, pattern_friend_carry) | identity | `first` | `entity_key` |
| **identity:** downstream refactoring tooling | identity | `Ast::first` | uses `Ast::entity_key` |

## 4. Results summary

The previous implementation, the fix and main were compared on the same inputs at
`-fclang-compat=19` and `22`, with clang++ 19 and 22 as additional references.

- Wrong-code shapes: a `static` function defined after the friend (global and namespace
  scope), an `extern "C"` definition after the friend, and a two-TU link where each TU
  defines `static void fresh(int)` after a shared header's friend. The previous
  implementation emitted external symbols (and failed the link with a multiple-definition
  error); with the fix the IR and the link result equal main's and clang's. The same holds
  with the friend carried in a PCH (snapshot and replay) and in a module interface (kinds
  1 and 2).
- Identity on those shapes with the fix: still one key (the friend and the later
  declaration both answer the friend), and `friend_entity` answers `NewFriendOnly(friend)`.
- Module export shapes (nine cases, module kinds 1 and 2, compat 19 and 22): an exported
  class template with a friend followed by a non-exported later function, class template,
  TU-scope function or non-templated-class friend is rejected as on main; the reverse,
  both-exported and ADL forms are accepted. The output equals main's.
- Further shapes found by a sweep of 30 function and class shapes: a reject-valid in
  contracts, an accepts-invalid in the C-language-linkage conflict table, a lost
  `-Wundefined-internal`, an unused `static` definition emitted externally, and an
  `extern "C"` block whose definition was emitted under the C++ mangled name while a second
  `extern "C"` declaration called an undefined C symbol. With the fix the logs equal
  main's.
- Identity shapes: the parse-level identity suite (16 tests) and the driver carry suite
  (8 tests: modules, header units, private module fragment, PCH snapshot and replay) pass
  with their key helpers on `entity_key`; the 55 single-TU shapes at both compat levels,
  the module shapes (kind 1 and kind 2 images, from-image confirmed) and the PCH shapes
  (snapshot, replay, `-include`) give the expected key counts. The friend-form, friend
  class-template instantiation, friend head reach, friend specialization canonical-form and
  local-friend suites pass (63 tests), as does the kiln_ast library suite (215 tests).
- Semantic equality with main: the 15 backward-link shapes are identical to main. Across 16
  conformance directories (written_refs, temp.friend, class.friend, basic.link, dcl.link,
  dcl.stc, dcl.contract.func, module.*, temp.inst, temp.arg.template, temp.class; 1440
  tests) the fix differs from the previous implementation in exactly one test,
  `written_refs/pattern-friend-joins.cpp`, whose golden needs three `template` use rows
  updated (the target is the namespace chain's first declaration, as on main; the `redecl`
  rows naming the friend are unchanged). The written-reference verifier with keys and
  declaration extents on is clean on 101 files at both compat levels.

An expected test change: the PCH snapshot format-record test (the schema hash changes
with the two new cold maps).

## 5. Amended spec/ast.md §4.4 text

(a) In the bullet "For a friend's first declaration", replace the parenthesis ending
"when the friend's class is templated, it joins the friend's group instead: see below)"
with:

> (a later namespace-scope redeclaration links its `prev` back to it; a friend of a
> templated class's pattern is no declaration of the namespace's chain and only keys the
> entity: see below).

(b) In the bullet "Friends of a templated class's pattern", replace "so a client keying
entities by their first declaration sees one entity" with "so a client keying entities by
`Ast::entity_key` (below) sees one entity".

(c) Replace the first sub-bullet of the first-declaration bullet ("The first declaration
outside any templated class ... joins the friend's group *ahead of the chain* ...") with:

> - The first declaration outside any templated class — at namespace scope, or an
>   unqualified friend of a non-templated class, which declares the name in the
>   namespace too — is *keyed by* the friend (`Ast::link_after_pattern_friend`), in a
>   side relation of the arena (`ColdDeclData::pattern_friend_key`, with its inverse
>   `pattern_friend_keyed`). Nothing else changes. That declaration stays the first
>   declaration of its own redeclaration group: `Ast::first` of it and of every later
>   redeclaration is that declaration, its `Ast::prev` is `None`, and its type is its
>   own. The friend stays alone in the group it was created with: `Ast::first` and
>   `Ast::latest` of the friend are the friend, it has no `Ast::definition`, and
>   `Ast::redecls_of` it yields the friend only. So everything that is read from an
>   entity's first declaration or from its chain — linkage and language linkage (§4.5),
>   module ownership, export and reachability, mangling, visibility, the
>   first-declaration rules ([dcl.fct.def.delete], [dcl.contract.func], [dcl.inline],
>   default arguments), and the types and template keys that refer to `first` — is that
>   of the declarations outside the pattern, exactly as if the friend had not been
>   declared, and the friend stays invisible to ordinary lookup.

(d) Second sub-bullet: replace "that friend joins the group the same way" with "that
friend is keyed the same way". Third sub-bullet: replace "and its instantiated friend
joins the first friend's group" with "and its instantiated friend, when it is the first
declaration outside the patterns, is keyed by the first friend".

(e) Replace "`Ast::pattern_friend_first(d)` names the friend a declaration was linked
after (a template for a template); `Ast::is_pattern_friend_link` holds for such a friend
too." with:

> `Ast::pattern_friend_first(d)` names the friend that keys the entity of `d`, the first
> declaration outside the patterns (a template for a template), and
> `Ast::pattern_friend_declared(f)` names that declaration for the friend.
> `Ast::is_pattern_friend_link` does not hold for a friend that keys its entity: it is
> alone in its group.

(f) Replace the function-template limit's reason ("a function template's specializations
are made from its first declaration's pattern, which, a friend's, is a level deeper
(its parameters follow the enclosing class's); linking them is follow-up WP-5145") with:

> A friend function template that is the first declaration keeps two keys with the later
> namespace template: the joining rule covers non-template functions and class templates
> only (follow-up WP-5145).

(g) Add after the first-declaration bullet:

> - **The entity key.** `Ast::entity_key(d)` is the declaration that identifies `d`'s
>   entity to a client that asks which entity a declaration belongs to (downstream
>   refactoring tooling keys its entities by it): `Ast::first(d)`, or, when a friend of a
>   templated class's pattern keys the entity (above), that friend — a template for a
>   template, the pattern for a pattern, like `Ast::first`. It is O(1), idempotent, and
>   equal for all declarations of one entity, the friends of templated classes' patterns
>   linked to it included. `Ast::friend_entity`, the declarative-name rows of §18.4
>   (`redecl`, `elaborated`) and a module image's `pattern_friend_firsts` name it. A
>   written-reference row holds the declaration lookup or overload resolution selected;
>   its entity is `Ast::entity_key` of that declaration. No property of an entity is
>   read through `entity_key`: every property is the redeclaration chain's
>   (`Ast::first`), which a keying friend is never part of.
> - **Invariant.** A friend that keys an entity is alone in its redeclaration group, and
>   a friend linked off a chain is never visited from it: for a declaration `d` that is
>   neither, none of `Ast::first(d)`, `Ast::prev(d)`, `Ast::latest(d)`,
>   `Ast::definition(d)` and `Ast::redecls_of(d)` yields such a friend, and following
>   `Ast::prev` from `d` ends at `Ast::first(d)`.

(h) In the `Ast::friend_entity` bullet: "`NewFriendOnly(d)` ... also once a later
declaration joined its group" becomes "... also once a later declaration is keyed by
it"; "`Redeclares(first)` ... the entity's first declaration" becomes "the entity's key
(`Ast::entity_key`)". In the carry paragraph: "lists a written declaration linked after
a friend ..., with that friend, in `pattern_friend_firsts`, and the importer links both
again" becomes "lists a written declaration keyed by a friend ..., with that friend, in
`pattern_friend_firsts`, and the importer records both relations again".

The "Acyclic `prev` chains" invariant at the top of §4.4 holds again as written; the
previous implementation broke it for the joined declaration.

## 6. Change list

`probe.diff` is a reference patch for most of the code and test changes below.

A. kiln_ast, representation
1. `crates/kiln_ast/src/decl.rs`: `ColdDeclData` gains `pattern_friend_key` and
   `pattern_friend_keyed` (`ColdMap<DeclId, DeclId>`, as in `probe.diff`). Add both to
   `rows()` and raise `[MemRow; 44]` to 46 (the reference patch leaves the memory rows
   out).
2. `crates/kiln_ast/src/slot.rs` `COLD_MAP_NAMES` and `crates/kiln_ast/src/roles.rs`
   (`cold("ColdDeclData", "pattern_friend_key", D, D)`, same for `..._keyed`), as in
   `probe.diff`; regenerate `view_descriptors.txt` if its test asks.
3. `crates/kiln_ast/src/ast.rs`: `link_after_pattern_friend` as in `probe.diff` (two map
   inserts, nothing else; the `group.latest != dp` guard is dropped on purpose, `d` need
   only be first; the two `contains` guards keep the relation 1:1). Add `entity_key`
   and `pattern_friend_declared`; `pattern_friend_first` reads the map. Rewrite the doc
   comments of these and of `is_pattern_friend_link`.
4. `crates/kiln_ast/src/friend_form.rs` `friend_entity`: `entity` closure through
   `entity_key`.

B. kiln_parse, declarative-name rows only
5. `crates/kiln_parse/src/written_refs.rs` `note_declarator_ref` and the two tag sites
   in `crates/kiln_parse/src/decl.rs`: `entity_key` instead of `first`, as in
   `probe.diff`. Touch no use-row producer.

C. kiln_sema, remove what served the join
6. `crates/kiln_sema/src/templ/ttarg.rs`: delete the `is_pattern_friend_link(a)` /
   `latest(a)` line of the previous implementation (done in `probe.diff`).
7. `crates/kiln_sema/src/decl.rs`: no logic change. Reword the doc comments that say
   "joins the friend's redeclaration group" (`link_after_pattern_friend_fn`,
   `link_after_pattern_friends`, `link_after_pattern_friend_class`,
   `link_instantiated_pattern_friend_class`, `keys_pattern_friend_fn`,
   `is_undeclared_pattern_friend_fn`, `Sema::pattern_friend_class_firsts`) to "is keyed
   by the friend". In `link_after_pattern_friends` the "before `d` becomes its latest
   declaration" ordering remark no longer applies.
8. Keep: the two `except.rs` patches, `bmi_image/templ.rs` `template_prev`, the
   `is_pattern_friend_link` record rule in `bmi_image.rs` (all backward link);
   `templ/subst/decls.rs` (`push_friend(first(t_inst))` is main's value again).

D. Carry
9. `crates/kiln_sema/src/bmi_image.rs`: no format or code change; fix the version-205
   doc comment and `pattern_friend_links_section` comment wording (keyed, not joined).
   `spec/modules.md`: same wording in the `pattern_friend_firsts` sentence.
10. `crates/kiln_driver/src/pch_snapshot.rs` and `pch-snapshot-format.txt`: the schema
    hash changes; replace this change's own line (the test prints the new hash) and
    extend the version comment with the two cold maps.

E. Spec, changelog
11. `spec/ast.md` §4.4 as in section 5. `changelog.d/wp-5134.md`: first bullet "a client
    keying entities by `Ast::entity_key`"; second bullet: the later declaration is keyed
    by the friend, `Ast::first` of it is unchanged, `Ast::entity_key` of both is the
    friend; add `Ast::entity_key` and `Ast::pattern_friend_declared` under Added.
    Public text calls the consumer "downstream refactoring tooling" or "a client".

F. Tests (rows to pin)
12. `crates/kiln_parse/tests/pattern_friend_identity.rs`, as in `probe.diff`: key helper
    on `entity_key`, skipping implicit specializations (`spec_info(d).is_some()`: the
    specialization is made from the namespace template again); the group-internals
    assertions become `(entity_key(l), first(l), prev(l)) == (friend, l, None)`,
    `pattern_friend_declared(friend) == Some(l)`, `redecls_of(friend) == [friend]`,
    `definition(friend) == None`, `!is_pattern_friend_link(friend)`, and the friend's
    pattern record type differs from the namespace record's.
13. `crates/kiln_driver/tests/pattern_friend_carry.rs`: both key helpers on
    `entity_key` (as in `probe.diff`).
14. `tests/conformance/written_refs/pattern-friend-joins.refs`: three `template` rows
    change target (11:5, 19:6, 25:6); nothing else.
15. New semantic-equality tests (the regression class that earlier implementation states
    never pinned):
    - IR: `static` after the friend (`define internal ... @_ZL5freshi`), the same in a
      namespace, `extern "C"` (`@fresh`), an `extern "C"` block plus a second
      `extern "C"` declaration that is called, unused `static` emits nothing.
    - Two-TU link test: header with the friend, two TUs with `static void fresh(int)`.
    - The same through a PCH (snapshot and replay) and a module interface (kinds 1, 2).
    - Modules, compile-fail: exported class template with the friend, non-exported later
      function / class template / TU-scope function / non-templated-class friend, used
      by an importer; compile-ok for the reverse and both-exported forms. Kinds 1 and 2.
    - `void fresh(int x) pre(x > 0);` plus definition after the friend compiles.
    - `extern "C" void fresh(int) {}` then `namespace q { extern "C" int fresh; }` is an
      error. `static void fresh(int);` used and undefined warns.
16. An invariant test over the identity-test sources (all shapes of
    pattern_friend_identity, plus the carry units after import/restore): for every
    declaration `d` with `!is_pattern_friend_link(d)` and
    `pattern_friend_declared(d).is_none()`, none of `first(d)`, `prev(d)`, `latest(d)`,
    `definition(d)`, `redecls_of(d)` satisfies either predicate, and following `prev`
    from `d` ends at `first(d)`; for every keying friend `f`, `redecls_of(f) == [f]`.
    This is the test that makes a future reintroduction of a join fail loudly.

G. Not in this package
- Friend function templates as first declarations stay two keys (WP-5145). With the
  side relation the "a level deeper" obstacle is gone on the representation side; what
  remains is extending the joining rule.

## 7. Residual risk and observations outside the package

- The backward link still changes `first` / `prev` of the pattern friend *itself*
  (never of a declaration outside the pattern). Readers that are handed a pattern friend
  directly are few (the class's friend list, friend instantiation, the exception
  specification code, the image writer, dumps); the three patches of the previous
  implementation for them stay. No finding stands against it and the checked shapes equal
  main, so it is unchanged. If a hole is found there later, the same relation can carry it
  (`entity_key(friend)` from a map, the friend alone in its group) and invariant P
  becomes total.
- Not exercised: reflection queries (`<meta>` was unavailable in the checking
  environment) and the tooling queries in kiln_driver (requal, using_directive_openings).
  Both are semantic readers and get main's answers by P.
- Pre-existing, also on main: an interface that itself instantiates `C<int>` (so the
  instantiated friend declares `n::fresh` in the interface) and whose later `n::fresh`
  is not exported: kiln (main, the previous implementation, the fix) accepts the
  importer's `n::fresh(1)`, clang 19/22 reject. Not caused by this package.
- Not exercised: a block-scope `extern` declaration as the first declaration outside the
  patterns followed by a namespace-scope one (the joining rule is unchanged, so the
  previous implementation and the fix agree whatever it does).
