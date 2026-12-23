# WP-5596 round 3: design review of the lexical lists

Head reviewed: `2d63ed293a30` on base `301d44dbb`. **Nothing was run**: no build, no
compiler, no test. Every statement about the code below rests on reading the sources at
that head and is marked **(read)**; line numbers are of that head. A statement marked
**(lead)** is a defect predicted from reading that must be reproduced before it is fixed.

## A. Verdict

1. The overlay design is sound and stays: storage, accessors, snapshot form and the
   untouched compiler lists need no change. What is wrong is how the owner is computed
   and what the checks compare against.
2. The owner must be the top of ONE stack of open lexical containers that also holds the
   namespace blocks, linkage-specifications and `export` declarations (empty stack = the
   translation unit), compared with the list the compiler already put the class in. No
   arm may read the semantic context. The implementer's `Block` proposal is confirmed.
3. "No position is named, so none can be missed" is true only for the ONE call that
   places a tag (`decl.rs:13467-13473`). Nine other creation sites of user-written
   classes take their list from `Sema::ctx`; the stack itself can be open at the wrong
   time. So completeness cannot rest on the rule alone: it needs the text check of (E).
4. Reading found three more leads beside F17, none in the round-2 tests: a GNU attribute
   after a class's `}` (C.4), an explicit specialization written by an importer (F.2),
   and the reopened-namespace form of F17 (B, row 2).
5. Round 3 is feasible as a patch of `lexical_owner.rs`, one accessor, one verifier pass
   and tests. No different approach is needed.

## B. The owner rule (question 1)

**Normative.** The lexical containers are: the translation unit; a namespace block
(each opening, each component of `namespace a::b {`); a linkage-specification, with or
without braces; an `export` declaration, with or without braces; a class body from its
`{` to its `}`, and again while that class's delayed member parts are parsed; a
statement (a constructor's mem-initializers and a function-try-block's handlers belong
to the body statement). An enumerator-list, a parameter list, a template parameter list,
a requires-expression and a lambda-expression outside its body are not containers. The
parser keeps the containers that are open around the token it is at, innermost last. A
class or enumeration the text declares has as lexical owner the innermost open container
at the moment it is declared: if that is a scope `K` and the compiler's own list of the
class (`DeclArena::lexical_ctx`) is not `K`, the overlay lists it in `K` after the last
member `K` then has; if it is a statement, the statement lists it. Nothing else is read.

**State to read (read).** `Sema::lexical_owners` (`kiln_sema/src/lib.rs:845`), a
`Vec<LexicalOwner>` with `Class`, `Stmt`, `None` (`lexical_owner.rs:22-36`), pushed by
`open_lexical_class` (parser: `kiln_parse/src/class.rs:743`, `:840`), `open_lexical_stmt`
(`stmt.rs:49`, `in_lexical_stmt` at `stmt.rs:153`, `class.rs:1216`) and
`open_lexical_none` (`decl.rs:12998`, substitutions). It has no entry for a block, so
`lexical_tag_context` falls to `enclosing_block(ctx)` (`lexical_owner.rs:93`, `:100-113`),
which walks `lexical_ctx` up from the SEMANTIC context. That arm is F17.

**Why not `Sema::ctx`, and why not "the list of the carrier".** At namespace scope with
nothing else entered, `Sema::ctx` IS the block being parsed: `act_on_start_namespace`
sets `self.ctx = ns` (`decl.rs:15560`), `act_on_finish_namespace` restores the lexical
parent (`:15593`), likewise the linkage-specification (`:15619`, `:15632`) and `export`
(`modules/mod.rs:696-698`, `:721`) (read). A carrier's own list is that `ctx`:
`decl_contexts` returns `(qualifier, self.ctx)` (`decl.rs:4244-4251`) (read). But `ctx`
is assigned in about 50 places (declarator scopes `decl.rs:1104`, enumerations `:14937`,
functions `:12142`, lambdas, contracts, access checks) (read), so at the moment a tag is
made inside a declarator it is not the container; and a carrier does not exist yet when
its parameter's class is declared, and has no list at block scope. So the owner cannot
be DEFINED as the carrier's list. It can be TIED to it: a block is pushed in the same
action that makes `ctx` the block, so stack and carrier list agree by construction at
every block, and (E) checks both against the text.

**The change.** Add `LexicalOwner::Block(DeclId)`. Push in `act_on_start_namespace`
(after `decl.rs:15559`), `act_on_start_linkage_spec` (`:15618`, only when a
linkage-specification is made: an unknown language string makes none and its
declarations belong to the block around, `:15611`), `act_on_start_export`
(`modules/mod.rs:697`); pop in the three finish actions. The empty stack means
`self.ast.tu`: do NOT store the unit at the bottom, because `lexical_owners` is a
transient snapshot field that must be at rest, i.e. as a fresh `Sema` has it
(`snap.rs:282-284`, `:345`) (read). Delete `enclosing_block`, the `None =>` arm and the
`!reference && member_list(ctx)` shortcut (`lexical_owner.rs:87-89`). One function
replaces `lexical_tag_context` + `place_tag`:

```
place_written_tag(d):                       // C++; the only reader of the stack
  listed = decls.lexical_ctx(d)             // where the compiler's lists have d
  match lexical_owners.last():
    Some(None)            -> nothing        // a substitution
    Some(Stmt)            -> if member_list(listed) is none: stmt_tags.push(d)
    Some(Class(k)|Block(k)) or empty (k = tu)
                          -> if listed != k: ast.place_tag_in_scope(k, d)
```

and `decl.rs:13469-13473` becomes: C keeps `collect_stmt_tag(d, self.ctx)` as at the
head; C++ calls `place_written_tag(d)` for every tag, qualified or not, reference or
not. `place_tag_in_scope` already hides `d` from the list of `listed`
(`lexical_lists.rs:158-161`) (read). The `Stmt` arm with a member list holding `d` is
reachable only in ill-formed text as far as reading shows (a statement expression
outside a function, a qualified block declaration); (E) reports it if it ever is not.

| Position (owner by the new rule) | Head | Is it where the text is |
|---|---|---|
| `int n::S::x = sizeof(struct Q *);` at unit level, also noexcept-specifier, trailing requires-clause, parameter of `void n::S::f(struct Q *)` | head: first block of `n`; new: the unit | yes |
| the same inside a SECOND block `namespace n { int S::x = sizeof(struct Q *); }` | head: FIRST block (`enclosing_block` of the semantic context) (lead); new: second block | yes |
| base clause of `struct n::S::I : B<struct Q *> { }`; text before the name (`alignas`) | head: `n` / unit; new: the block being parsed. The class container opens only after the base clause (`class.rs:728-743`) (read) | yes |
| body of `struct n::S::I { struct Q *p; }` | `I` (new declaration of this unit, `decl.rs:13464`) | yes |
| `enum n::S::E : int { e = sizeof(struct Q *) }` | head: `n`; new: block being parsed (an enumerator-list is no container) | yes, by the rule's definition |
| friend declaration `friend void ff(struct Q *);`, qualified friend | the class (top is `Class`) | yes |
| template parameter list and default arguments, requires-clause, at namespace scope | the block | yes |
| contract of a namespace-scope function, also replayed after the body for a deduced return type (`kiln_parse/src/decl.rs:7333-7354`: the body statement is closed by then) | the block | yes |
| default argument, default member initializer, exception specification, contract of a member, replayed after the class (`class.rs:840`) | the class | yes |
| lambda in a namespace-scope initializer: parameters and contracts (`lambda.rs:268`, `:283`: before or after the body statement) / body | the block / the statement | yes |
| declarator of an explicit specialization or explicit instantiation | the block | yes |
| `extern "C" void f(struct Q *);` and `export void f(struct Q *);` without braces | the `LinkageSpec` / `Export`, whose list also gets `f` | yes |
| GNU attribute after the `}` of a class: `struct S { } __attribute__((aligned(sizeof(struct Q *))));` | head AND new rule as proposed: `S`, because the attribute is parsed at `class.rs:767-787` and the class closes at `:798` (lead) | NO: move `close_lexical_class` to right after the `}` (`class.rs:762`) |
| after a PCH | stack is at rest (empty): the unit | yes |
| module-restored namespace named by a qualifier | the importer's own block or unit; no restored scope can be on the stack, the image builder never opens a container (`bmi_image.rs:7016-7019`) | yes |
| C | unchanged: `lexical_ctx` is `self.ctx` (`decl.rs:13452`): unit, struct body, enumeration; statements collect | yes, except that C lists an enumerator's class in the enumeration (spec 6.1 says so; keep, state it as the one exception) |

## C. Completeness by construction (question 2)

**What is true (read).** The parser declares a class-key or `enum` tag through ONE call,
`act_on_tag_qual` at `kiln_parse/src/decl.rs:3583`; `act_on_tag_impl` creates through
`new_tag_decl` (`kiln_sema/src/decl.rs:13464`, `:13601-13618`) and the next statement is
the placement (`:13467-13473`). With the rule of (B) that statement reads one piece of
state, which only class, statement and block open/close maintain. For every tag that
reaches it, no position is named.

**Block pairs: confirmed (read).** `act_on_start_namespace` / `_linkage_spec` /
`_export` have exactly the parser callers `kiln_parse/src/decl.rs:603`, `:610`, `:812`,
`modules.rs:312`, finished at `decl.rs:643`, `:850`, `modules.rs:328` with no early
return between. The other makers of these kinds are not text: `bmi_image/scope.rs:631`,
`:684`, `:688` (image), `builtins.rs:869` (built-ins), test code.

**What is NOT true: creation paths that do not reach `decl.rs:13467` (read).**

| # | Path | Site | List it gets |
|---|---|---|---|
| 1 | friend class first declared by `friend struct G;` | `decl.rs:13751`, record at `:13834` (returns at `:13140` before the placement) | `self.ctx` |
| 2 | friend class template | `decl.rs:14374`, `:14407`, `:14504` | `self.ctx` |
| 3 | qualified friend class template | `decl.rs:14584`, `:14602` | `self.ctx` |
| 4 | friend class of a local class | `local_friend.rs:562` | `self.ctx` |
| 5 | partial specialization | `templ/spec.rs:879-892` | `self.ctx` |
| 6 | explicit specialization (reuses the id of the first mention) and its redeclaration | `templ/spec.rs:1286-1287`, `:1249-1250` | `self.ctx` |
| 7 | explicit instantiation redeclarations | `templ/spec.rs:1385`, `:1779`, `:1792`, `:1861` | `self.ctx` |
| 8 | recovery class of a bad template-id tag | `templ/spec.rs:397-398` | `self.ctx` |
| 9 | member class of a specialization, defined: returns the existing `inst` | `decl.rs:13370-13372` | as made |
| 10 | closure type | `lambda/mod.rs:488` | none (`Unlisted::ClosureType`) |
| 11 | not text: instantiation (`templ/subst/decls.rs:3290`, `act_on_tag` at `templ/class.rs:4235`, `subst/anon.rs:55`, `subst/decls.rs:2646`, `subst/local.rs:99`, `subst/mod.rs:3398`), image (`bmi_image.rs:7302`, `:7351`, `bmi_image/classtempl.rs:924-966`, `refs.rs:8526`, `:8654`), built-ins (`builtins.rs:153`, `new_delete.rs:219`) | | none or the image's |

Paths 1 to 9 are declarations of their own, written where a class body or a block is
the container, and there `self.ctx` is that container; reading found no well-formed
program in which it is not. But nothing in the code makes that so. They are the
candidates for the next missed position, and the reason (E) must cover every written
tag and friend tag, not only placed ones.

**The stack can be open at the wrong time.** The claim also needs every container to be
open exactly over its text. Found by reading: C.4, the trailing attribute (table in B).
Delayed parts are covered (the class is reopened, `class.rs:840`); late contracts are
replayed outside the body statement. Not determined: thread-safety attribute arguments
(`attr.rs:1785-1794`, `class.rs:2696-2708`) and any other token replay.

**The `!reference` shortcut (implementer's item): remove it.** With the comparison made
against `lexical_ctx(d)`, a non-reference tag gets an overlay entry only when it is
declared or defined while the top container is not `self.ctx`. Reading found that only
in ill-formed C++ (a class defined in a parameter clause or `sizeof` of an out-of-line
declaration, `tag_home`, `decl.rs:13710`); there the stack answer is the text. No
well-formed program that needs the guard was found (read; alias-declarations,
anonymous structs, local classes, lambda bodies, delayed parts were considered).

## D. "Written out of line" (question 3, F18)

Decision: (a), an accessor of its own; the formula leaves doc, spec, changelog, PR text.

**Definition.** `Ast::is_written_out_of_line(d)` is true exactly when the unit's text
declares `d` by a qualified name: its declarator-id is a qualified-id
([dcl.meaning.general]/1), or its class-head-name or enum-head-name has a
nested-name-specifier ([class.pre], [dcl.enum]), and the declaration is not a friend
declaration. It says how the declaration is NAMED, not where it stands; with
`is_lexically_placed_tag` it gives the three disjoint reasons for
`lexical_owner(d) != ctx(d)`: placed, written out of line, or neither (friend, reopened
or transparent block, C tag in a struct).

**Computation (read).** `Ast::decl_qualifier(d).is_some()` (`kiln_ast/src/ast.rs:1373`)
and `kind(d)` not in `Using`, `UnresolvedUsingValue`, `UnresolvedUsingTypename`,
`Friend`, and `misc(d).friend() == FriendKind::None`. The kind filter is REQUIRED and is
missing from the implementer's proposal: a using-declaration answers its own
nested-name-specifier through the same accessor (`ast.rs:1345-1353`, `using.rs:1595`).
Recorded for: every declarator with a written qualifier (`decl.rs:5247-5250`: functions,
variables, static data members; a template forwards to its pattern); tags used as
`Declaration` or `Definition` (`decl.rs:13491-13497`: nested class, enumeration, opaque
enumeration; not an invalid or redefined one); class specializations
(`templ/spec.rs:424`, `:438`); function and variable specializations
(`templ/funcs.rs:2238`, `templ/var.rs:858`); the friend declaration of a qualified
friend (`class/friend.rs:1473`, `:1773`). NOT recorded for a namespace
(`decl.rs:15474-15562` has no such call), so `namespace a::b { }` answers false. An
image carries the table for every carried declaration (`bmi_image/written.rs:243-255`,
`:886`); the PCH carries `ColdDeclData` (assumed from WP-3690 on main, not verified in
the snapshot code). The accessor is total: it needs no `NotRecorded`.

| Declaration | Answer | Why |
|---|---|---|
| F18(a) second `c` in `namespace b { namespace c { int y; } }`; second `a` after `extern "C++" { namespace a { } }` | false | a namespace has no recorded qualifier |
| F18(b) `friend void ff(int);`, `friend void hidden(S) { }`, `friend struct G;` | false | unqualified; a qualified friend is false by the friend test |
| F18(c) C `struct S { struct P0 *p; };`, `P0` | false | no qualifier |
| F17 `int n::S::x = ...`, `struct n::S::I : ... { }`, `enum n::S::E2 : int { ... }` | true | qualified declarator-id / head name |
| F17 `Q1`, `Q2`, `Q4` | false; `is_lexically_placed_tag` is true | first declared inside another declaration |
| out-of-line member function, static data member, nested class, member template definitions | true | qualifier recorded (template: through its pattern) |
| explicit specialization `template<> struct n::X<int> { };` written outside `n` | true | `templ/spec.rs:438` |
| explicit specialization written unqualified in another block of its namespace | false | no qualifier; the block is a reopening |
| friend function defined in a class | false | |
| `void f() { void g(); }`, block-scope `extern int v;` | false | a qualified block declaration is dropped or unqualified (`decl.rs:5234-5244`) |
| `using n::x;` | false | kind filter |
| `namespace n { void f(); void n::f() { } }`, `void ::g() { }` | TRUE | qualified name although inside its own namespace; state it in the doc: a client that wants "outside its namespace" compares `primary_context` of owner and context in addition |
| an explicit instantiation | no declaration of its own; `explicit_inst_qualifiers` | |

## E. The check that replaces enumeration (question 4, F19)

**Is the range information there? (read)** Only in part. Compound statements always
have `loc()` (the `{`) and `StmtArena::rbrace(s)` (`kiln_ast/src/stmt.rs:869`). The
braces of a class, namespace block, linkage-specification, `export` block and the
extent of a function body with its ctor-initializer and handlers are the `body` span of
the declaration-extent row (spec 19.2), and that table is opt-in
(`kiln_parse/src/lib.rs:639`); `cargo xtask test` sets only the verifier variable
(`xtask/src/test/runner.rs:1622-1624`). Do NOT let the verifier switch the extent table
on: it is part of the PCH identity and of the module cache key (spec 19.6), costs 48
bytes per declaration, and the suite would stop testing the default configuration.

**Where the spans come from.** The parser helpers that write `body` see the brace
tokens in every compile and return early when the table is off:
`ext_body` (`kiln_parse/src/extents.rs:538-547`; called for a class at `class.rs:764`,
directly after the `}` and BEFORE the trailing attributes, a linkage-specification at
`decl.rs:829`, a function body at `decl.rs:7349`, the `export` block in `modules.rs`),
`ext_set_body` (late member bodies, `class.rs:2604`), `ext_namespace_rows`
(`decl.rs:640`). In verify mode each of them also appends `(DeclId, Span)` to a
transient, unsnapshotted `Sema` list, before the early return; the two brace-less forms
(`decl.rs:831-843`, `modules.rs:323`) append the span of their one declaration. These
sites are not the sites that push the stack, so a container closed late (C.4) or a tag
that asked something else (F17) cannot hide. Cost off: one branch per body.

**The check** (in `report_lexical_list_faults`, which gets the source manager as
`report_decl_order_violations` does, `kiln_parse/src/lib.rs:878-882`). Positions are
compared after lifting to the main file: `expansion_loc` then `include_loc` repeatedly
(`kiln_source/src/manager.rs:3237`, `:2602`). For every class or enumeration `d` of this
unit that is user-written (`is_written_tag`, `lexical_lists.rs:651-658`, plus tags with
a friend kind and explicit or partial specializations), with `L` the lifted `loc(d)`:

- `S(d)`: the scope whose span (class, namespace block, linkage-specification, `export`)
  is the innermost containing `L`; equal spans (`namespace a::b {`) give the greatest
  id; none gives the unit.
- `T(d)`: whether a function-body span or a `CompoundStmt` inside `S(d)` contains `L`.
- If `T(d)`: `d` must be in a `DeclStmt`'s lexical declarations or a side list, and in
  no scope's list. Otherwise: `lexical_owner(d) == S(d)` and `d` (a pattern: its
  template) is in `lexical_members(S(d))`. Anything else is the new fault
  `LexicalListFault::Text { decl, written_in }`.
- Also new, without any span: `OwnerNotRecorded`: `lexical_owner(d)` is a scope with
  `!has_lexical_lists` for a recorded `d` (F17 part 1, stated as an invariant).

This is `check_matrix_program` (`elaborated_lexical_lists.rs:1249-1295`) with its `None`
arm completed and moved to where every compile runs it. The matrix stays as second
line and must derive its expectation without kiln: each scope wrapper states which of
its braces is which container; the test finds the innermost unclosed `{` before the
marker name in the SOURCE STRING and compares the named container with
`lexical_owner`. That also covers what the verifier cannot: a container kind that has
neither a stack entry nor a span.

**What it cannot see: skipped, counted, printed, never silent.** Counts per reason go
beside the `Unlisted` counts of `-fdump-ast=lexical`; the matrix asserts all are 0.

| Reason | Case |
|---|---|
| `SameExpansion` | `L` lifts to the same offset as a bound of a candidate span: tag and brace from one macro expansion or one `#include` line |
| `BeforeParse` | tag made before this parse began (a PCH prefix; checked when the PCH was built) |
| `Restored` | image-restored declaration (`NotRecorded`) |
| `Unliftable` | invalid location, or one that does not lift to the main file (a replayed module's source, not determined) |
| `CEnumerator` | C: the owner is an enumeration (the stated exception of B) |
| `UnitErrors` | the unit reported an error (F) |

## F. Rulings proposed

**F.1 Ill-formed units (F20).** In a unit for which `Sema::has_errors()`
(`kiln_sema/src/lib.rs:2215`) is true, the verifier reports ONLY `Repeated` (a
declaration in two lists or twice in one) and `Owner` (an entry whose owner is not the
list's scope): both are properties of the overlay itself and hold whatever recovery
dropped. `Unlisted`, `Placed`, `Order`, `Text`, `OwnerNotRecorded` are not evaluated.
Spec sentence: "in a unit with an error the lexical lists are best effort; no
declaration is in two of them." Both F20 programs become tests whose expected output
is exactly their own diagnostics under the variable.

**F.2 Module-restored owners (question 6, F17 part 1).** With the rule of (B) the owner
of a placed class is the unit, a block this unit's parse created, or a class whose body
this unit's parse opened; a statement-listed class has the function being defined here.
`has_decl` is false only inside the id ranges of `build_image_records`
(`lexical_lists.rs:102-106`, `bmi_image.rs:7016-7019`). One case is left (lead): a
class whose BODY is this unit's text but whose declaration id is the image's. An
explicit specialization keeps the id of its first mention (`templ/spec.rs:1286-1287`),
and `decl.rs:13372` returns an existing member class. Program to run first:

```
// m.cppm:  export module m; export template<class T> struct X; export X<int> *gp;
// u.cpp:   import m;  template<> struct X<int> { struct Q *p; };
```

Expected by reading: `Q` is placed with owner `X<int>`, `lexical_members(X<int>)` is
`Err(NotRecorded)`, and `lexical_owner(X<int>)` is `Err` although the unit's list holds
it. If it reproduces: `open_lexical_class(c)` on a restored `c` records `c` in a sorted
`reopened` list of the overlay and `has_decl` answers true for it (a stored-form change
inside this package's own format number). If it does not reproduce, pin the program as
a test and change nothing. `OwnerNotRecorded` guards the invariant either way.

## G. Round-3 order

1. **Reproduce the leads before any change** and record the output in the PR: B row 2
   (reopened namespace), C.4 (trailing attribute), F.2 (importer specialization),
   and both F17 programs. A lead that does not reproduce becomes a pinned test only.
2. **F17.** `LexicalOwner::Block`, pushed and popped in the three sema actions; empty
   stack is the unit; delete `enclosing_block`, the fallback arm and the `!reference`
   shortcut; `place_written_tag` compares with `lexical_ctx(d)`; C branch unchanged.
   Tests: the four forms (initializer, base clause, enumerator, noexcept) times
   {textual, after a PCH, image-restored namespace, second block of the same namespace}.
3. **C.4.** Close the class container directly after its `}`. Test: trailing attribute
   on a namespace-scope, nested and local class.
4. **F19 verifier.** Verify-mode spans in the three `ext_*` helpers and the two
   brace-less sites; the `Text` and `OwnerNotRecorded` faults; skip counts in the dump.
   Unit tests in `lexical_lists.rs`: one fault per kind, one program per skip reason
   with its count. The whole existing suite must pass with the check on; every new
   fault it reports is a finding to fix or to state as a limit, not to exempt.
5. **F19 matrix.** Wrappers added: second namespace block, `extern "C++" { }`,
   `extern "C++"` without braces, `export { }`, `export` without braces; positions
   added: the four out-of-line forms, trailing attribute, lambda parameter at namespace
   scope; expectation from the source string (E). Kills M01 and M02 in their new place.
6. **F19 wiring.** (M13) a test-only switch, documented in spec/driver.md, that
   misplaces one named class; a driver test: with the verifier variable the compile
   fails with `drv_verify_lexical_lists`, without it it succeeds. (M14) an xtask unit
   test that `kiln_env` sets the variable. (M09, M10) snapshot corruptions: unsorted
   `members`; overlapping and unsorted `restored`. (M19) a class placed in an included
   file is absent from the main-file dump and present in the full one. (M08) has no
   line left after step 2; say so in the PR.
7. **F18.** `Ast::is_written_out_of_line` as in (D); remove the formula from
   `lexical_lists.rs:249-258`, spec 6.1 "Owner and context", `changelog.d/wp-5596.md:12-14`
   and the PR text; rewrite `a_placed_class_is_not_out_of_line`
   (`elaborated_lexical_lists.rs:1509`) as one test per row of the table in (D), each
   also after a PCH and through an image.
8. **F20.** The ruling F.1 with its two tests and the spec sentence.
9. **F.2** as its lead decides.
10. **Spec 6.1** rewritten around the paragraph of (B): containers listed, the C
    exception named, the third bullet ("neither: the semantic context") deleted.
11. **Measure and pin.** Parse time and peak memory of the three largest positive
    tests, verifier off, head against round 3 (expected: no change beyond one push and
    pop per block). Suite time with the verifier on. `pch-snapshot-format.txt`
    unchanged against the round-2 head unless step 9 adds `reopened`. Module images of
    the package's module tests byte-identical to main's. `git grep` for
    `enclosing_block` and for the out-of-line formula both empty.

**Cost and format (question 7).** The rule does not change the stored form: `owners`,
`members` (`owner`, `tag`, `after`), `stmt_tags`, `restored` (`lexical_lists.rs:54-84`)
already hold a block or the unit as owner (read). The spans and the stack are transient.
`is_written_out_of_line` is computed. Format 354 stays; only F.2, if it reproduces, adds
a field under the same number, which is this package's own. The module image is not
touched: no image writer reads the overlay (read: the only image-side change at the
head is the range mark, `bmi_image.rs:7016-7019`).

## H. Not determined by reading

- Whether each lead reproduces (B row 2, C.4, F.2). C.4 assumes that an attribute
  argument is parsed as an ordinary expression at `class.rs:767-787`.
- How a replayed module source reaches the parser, and whether the stack is at rest
  there; whether its locations lift to the main file.
- Whether any token replay other than class delayed parts and contracts runs with a
  container open that its text is not in (thread-safety attribute arguments).
- Whether a qualified friend's FUNCTION declaration (not its `Friend` node) carries
  both a recorded qualifier and a friend kind; the friend test of (D) assumes it does.
- Whether the PCH snapshot carries `decl_qualifier` for every kind (assumed).
- Whether `-fdump-ast=lexical` prints an owner so that two blocks of one namespace are
  told apart; the matrix of step 5 needs that (a location of the block).
- Whether the global and private module fragments open any declaration context of
  their own (none was found among the makers of scope kinds).
- Whether the `Stmt` arm can meet a class that a member list holds in well-formed C++
  (none found); in C it does for an enumerator inside a function, which the unchanged
  C branch keeps as at the head.
- What mutant M08 changed exactly; the recommendation to remove the guard rests on the
  case analysis of (C), not on the mutant.
- The scratch designator session (`kiln_parse/src/designator.rs:92`, `:184`) was not
  followed; it runs with the verifier off.
