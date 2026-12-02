# WP-4065 / WP-4066: in-place re-homing on the exact path, and the projection conditions that go with it

Design note. Basis: PR #1076 head `d363fb3bb` (exact path, `run_exact_path`, `DeclMap`), spec/driver.md "Exact-path
edited re-run", spec/ast.md §4.3.1-§4.3.3 and §18, `docs/design/ns-view-tags.md`, `docs/design/ns-view-requal.md`,
the placement query of PR #1092, and the client's stage-H conditions. Clause names are the working draft's. Probes
marked *run* were run at the PR head through `run_exact_path` or with the kiln binary, and with clang 19 where it
says so. Nothing lands from this note.

## 0. Decisions
- **Edit shape.** The text stays the edit: `file_edits` are the only bytes applied and the only bytes judged. A new
  block `ExactPathEdit.in_place` declares what some of those replacements *are* (a renamed opening, a wrap, a
  retargeted declaration), and kiln checks the declaration against the bytes token for token before it parses P′. A
  helper derives canonical replacements from the block for a client that prefers not to write them (§1).
- **Certification.** Invariant I is kept. Three rules change, for `Namespace` declarations only: the anchor accepts
  the declared name, the owner is compared by namespace entity and by segment, and entity coherence is stated over
  *sides* (§2). Non-namespace declarations keep I-entity exactly as it is; that is what catches a split friend or a
  colliding redeclaration.
- **I-sig is spelling-blind.** A parameter `legacy::C` that becomes `acme::C` compares equal when `C` maps. The one
  referent I-sig cannot compare existentially any more is a split namespace; it gets an expected side (§2.5).
- **Partial re-homes are not modelled; P′ judges them.** A class whose out-of-line members stay behind is ill-formed
  in P′ and comes back as attributed new errors (WP-4067), not as a static refusal. The cases that stay well-formed
  (friends, ADL, using-directives) are caught by I-entity or by the row verdicts (§3).
- **Stage H.** Namespace rows are judged by side; kept selection rows compare candidate kind and the
  using-declaration they were found through; the verdict table is plain data in P identifiers, with a digest of the
  judged edit (§4).
- **A mapped declaration is never a licence by itself.** Two probes re-home with every declaration mapped and a
  constant silently changed (ADL1, UD1). Only the row verdicts see them.
- **Holes in the current exact path** (all deny-safe, none unsound; §5): a nested namespace's owner is compared
  through the opening that *first* declared it; any replacement inside a kept declaration unmaps it; edits in
  skipped text are accepted without a word.
- **Plan.** Six packages, two of them independent of in-place (§6).

## 1. Edit shape
```rust
pub struct ExactPathEdit { /* file_edits, moves, paste_floor as today */ pub in_place: InPlaceMove }
pub struct InPlaceMove { pub renamed: Vec<RenamedOpening>, pub wraps: Vec<WrapRun>, pub retarget: Vec<Retarget> }
pub struct RenamedOpening { pub opening: DeclId, pub path: Vec<String> }   // new header names, outermost first
pub struct WrapRun { pub opening: DeclId, pub first: DeclId, pub last: DeclId }   // members that stay
pub struct Retarget { pub decl: DeclId, pub side: NsSide }
pub enum NsSide { Stays, Moved }
```
Every identifier is a P identifier. A failed check is `ExactPathError::InPlace(InPlaceViolation)`, a closed enum
(names in the rules below), raised before P′ is parsed unless marked *(P′)*.

### 1.1 Terms
- A namespace-definition `namespace a::b {` makes one `Namespace` declaration per component, all with the same
  extent (*run*: N1). Its **header** is the text from the first token of that extent through the `{`. The
  **opening** of a `RenamedOpening` or `WrapRun` is the innermost declaration of a header, the one that owns the
  members.
- A **segment** of an opening is a maximal piece of its body between wrap boundaries. An opening without wraps has
  one segment. Segment 0 starts at the opening's own header.
- The **tag** of a segment is the list of declared renames on its lexical chain, outermost first: for each
  enclosing segment (itself included) that lies under a renamed header and outside every stay run, the pair
  (P namespace, new name). A segment inside a stay run, and everything in an unedited opening, has the empty tag.
- A **side** of a P namespace is (namespace, tag). `Stays` is the empty tag, `Moved` the non-empty one. A namespace
  whose segments carry more than one non-empty tag: `TooManySides` (two targets for one namespace in one edit is a
  later widening; the model below does not depend on the limit, only `NsSide` does).

### 1.2 Renamed opening
R1. `opening` is a named `Namespace` declaration of P with an extent, written in a file (`NotAnOpening`,
    `UnnamedOpening`). `path` has one identifier per header component (`HeaderArity`; changing the depth of a
    header is a later widening), each a non-keyword identifier (`NotAnIdentifier`).
R2. Each component whose name changes has its name token spelled in the file, outside every macro invocation and
    outside every macro argument (`HeaderMacro`). The rest of the header may contain macros (an attribute macro
    stays where it is and expands as before).
R3. `file_edits` contains, for each changed component, exactly one replacement whose removed span is that name
    token and whose text is the new name, and no other replacement touches the header (`EditMismatch`).
R4. When the file is entered more than once and the opening is live in several instances (N3), one item covers all
    of them: kiln expands it to every `Namespace` declaration with the same file and extent, and each is certified.
    Two items giving one extent different names: `InstanceConflict`.
R5. Inline, `export`, attributes: untouched tokens of the header, so they carry over. Nothing to declare.

### 1.3 Wrap run
The run `first..=last` keeps its P namespace while the header above it is renamed. Let the **chain** be the
openings from the outermost renamed header enclosing `opening` (itself included) down to `opening`.
W1. `first` and `last` are declarations whose lexical parent is `opening`, in that order, in the file and instance
    of both of its braces (`WrapRun`). Some header of the chain is renamed (`WrapWithoutRename`). Runs of one
    opening do not overlap or touch (`WrapOverlap`; adjacent runs are one run).
W2. `file_edits` contains exactly two insertions for the run: one in the gap before `first`, one in the gap after
    `last`. Each offset passes `placement_admissible` with `Placement.opening == opening`, and `next == first`
    (before) or `prev == last` (after); a failure is `WrapPlacement(PlacementReason)`. So a wrap is never inside a
    skipped group, a macro invocation, a comment or a directive, never in a file entered twice outside its guard,
    and never across a linkage-specification or `export` block.
W3. The inserted text lexes, comments and white space aside, to exactly: one `}` per header of the chain, then the
    chain's headers outermost first. Before the run the headers are P's tokens unchanged; after the run they are P's
    tokens with the declared names (`WrapText`). No chain header contains a macro invocation (`WrapHeaderMacro`:
    the copy is read at a different point, where the macro may be defined differently; lifting this needs the
    per-name macro state of WP-4045).
W4. Both insertions lie in the same conditional group (`cond_at` gives the same innermost row, or none):
    `WrapSplitsConditional`. A wrap insertion is brace-neutral, so every configuration still parses; but a
    configuration that reads one insertion without the other puts members on the wrong side without an error
    (*run*, clang 19 and kiln: in W1 of §6.1, judged with `X` defined, `B` is in `acme`; with `X` undefined the
    same text is accepted and `B` is in `legacy`). With both insertions in one group they appear and disappear
    together, and the run with them. This is the one rule here that protects other configurations; the verdict
    itself is still for this one.
W5. A run at the start or the end of the body leaves an empty opening of the other side. It is allowed and
    certified like any other segment.

### 1.4 Retarget
T1. `decl` is a `UsingDirective`, a `NamespaceAlias`, or a `Using` whose qualifier ends in a namespace
    (`RetargetKind`). The P namespace it names has the declared side (`RetargetNoSuchSide`).
T2. A retarget is required exactly when the named namespace has two sides and the declaration is to name `Moved`.
    Without an entry the expected side is: the only side, else `Stays` (§2.5).
T3. The text change (`using namespace legacy;` to `using namespace acme;`) is an ordinary qualifier edit (§1.5).

### 1.5 Every replacement is accounted for
Each replacement of `file_edits` is classified once, in this order:
1. a declared name token (R3) or a declared wrap insertion (W2);
2. the removed range or the pasted span of a `MovedDecl` (today's rule);
3. a **qualifier edit**: it lies strictly inside the extent of a kept declaration, touches no declaration's name
   token, and both the removed and the inserted text lex to identifiers and `::` only (either may be empty), with no
   token merging at its ends and no macro invocation or macro argument around the removed tokens;
4. free text: as today, every declaration whose extent it touches is `ExtentChangedByEdit` (a braced scope survives
   an edit strictly inside its braces).

Class 3 is new and general (§2.2); it is what lets `void f(legacy::C)` become `void f(acme::C)` without `f` leaving
the map (*run*: C3, today `ExtentChangedByEdit` for `f`, for a function whose body is touched, and for its locals).

### 1.6 Directives (D6)
In place, directives are kept text. No rule changes:
- the removed spans are name tokens and qualifiers, which hold no directive; the inserted spans are names and
  wrap text, and a directive or `_Pragma` in one is refused as today;
- the shifted directive sequence of P must equal P′'s. This is also what catches a wrap insertion glued to the
  front of a directive line (`} namespace legacy {#ifdef X`: the `#ifdef` stops being a directive);
- members in a dead arm (`mode()` under `#ifdef NDEBUG` in r1) are not declarations of this unit and are not
  judged, but they are re-homed with their opening because nothing moves. This is the gain over cut and paste, which
  D6 refuses for the same text;
- `paste_floor` does not apply to in-place items: a renamed or reopened header is the image of a P opening, not a
  "new namespace opening", and translation order is unchanged (client proof ip1: in place `k() == 2` as before,
  pasted at the end of the last opening `k() == 1`).

### 1.7 Given or derived
Given, checked. Reasons: one source of truth for the emitted bytes (the client's rule "a verdict is valid only for
the edit that was judged" then needs no second text to agree with); formatting stays the client's; the check is a
raw lex of a few headers. `in_place_replacements(p_ast, p_sm, &InPlaceMove) -> Vec<FileEdit>` returns the canonical
bytes (name tokens; `} ` + headers + ` ` at the gap offsets the caller passes) for a client that wants them.

## 2. Certification
### 2.1 What the map looks like
- `forward` stays one-to-one. A wrapped opening maps to its segment 0. The other segments are in a side table
  `DeclMap::segments(opening) -> &[DeclId]` (P′ openings, in order), and `DeclMap::origin(d′)` answers
  `PreImage(d) | Segment { of, index } | New`. `pre_image` stays the strict inverse of `forward`.
- `DeclMap::ns_sides(n) -> &[(NsSide, DeclId)]`: for a P namespace, the P′ namespace of each side. Its inverse
  `ns_pre_images(n′)` lists every (P namespace, side) that landed in a P′ namespace. This pair is "the namespace
  compared as (namespace, side)".
- `lookup_ns_qualified_from_p` takes the side when the namespace has two.

### 2.2 I-anchor
- **Renamed header.** Same kind, same file, shifted start, header bytes equal outside the declared name tokens, and
  the P′ declaration's name is the declared name, spelled in the file (a new name that is a macro at that point
  fails here, *(P′)*). End: the opening's shifted `}`, or the first `}` of its first wrap insertion.
- **Segment `i > 0`.** The P′ `Namespace` declarations made by the wrap insertion's headers, located by the token
  offsets W3 established. Name as W3 says.
- **Kept member of a renamed or wrapped opening.** Unchanged rule: same file, shifted extent, byte-equal text.
- **Kept declaration with qualifier edits inside (rule Q).** Same file; extent mapped by a piecewise shift through
  the replacements inside it; bytes equal outside them; kind and name equal; its name token untouched. Interior
  declarations map by the same shift, recursively. The moved-block case of ns-view-requal.md §6 condition 1 is the
  same function applied to a pasted span.
  Sound because the anchor only chooses the candidate: the declared interface is then compared semantically by
  I-sig, and definition content by the row verdicts, whatever the new identifiers are.

### 2.3 I-owner
- **Non-namespace declarations.** As today, with one substitution: where the owner is a namespace opening, the
  expected owner is the image of the *segment* that holds the declaration, not `forward(opening)`.
- **Namespace declarations (rule O-ns, replaces the comparison by declaration id; see hole A in §5).**
  (L) the lexical parent of `d′` is the image of the segment that lexically holds `d`;
  (S) `d′`'s semantic parent is the namespace of its lexical parent exactly when `d`'s is. When neither is (an
      opening that extends a namespace of the inline namespace set, [namespace.def]), the two semantic parents
      correspond: some mapped opening of the one lands in the other.
  (S) is what refuses an opening that silently joins another namespace: `namespace acme { namespace x {` with a
  resident `acme::v1::x` in an inline `v1` extends `v1::x` (*run*, clang 19 and kiln: MG1), and a kept
  `namespace X` re-parented by an inserted inline namespace is unmapped today for the same reason (*run*: H1).

### 2.4 I-entity with sides
For every kind but `Namespace`: unchanged (one P group to one P′ group, both ways).
For namespaces, over mapped segments (segment 0 pairs and side-table entries alike):
- **E1, no undeclared split.** Two mapped segments of one P namespace with the same tag land in one P′ namespace.
  Segments with different tags may land in different ones. *This is the only way a P namespace maps to several P′
  namespaces.* With no `in_place` every tag is empty and E1 is today's rule.
- **E2, no undeclared merge.** Among the sides that land in one P′ namespace, at most one has the empty tag. So a
  re-homed side may join a resident namespace (`legacy`'s `Moved` side and the resident `acme`; their nested `x`
  likewise), and two namespaces that nobody renamed can never become one. Every join is listed in
  `ns_pre_images`.
- A violation poisons the segments of the groups involved, as today; their members follow as `OwnerUnmapped`.
- **Nested, inline, anonymous.** Tags are inherited, so a nested namespace under a renamed header splits by
  itself (j1: `legacy::x` has a `Moved` opening and a `Stays` opening; nothing names `x` in the edit). An anonymous
  namespace cannot be renamed, only inherit; its implicit using-directive, like an inline namespace's membership of
  its parent, is certified as an implicit declaration owned by its segment and needs no retarget. An inline
  namespace may be renamed or split like any other; what lookup then finds through it is a row question.
- **Other files, several inclusions.** An opening in an unedited file has the empty tag. A header entered twice
  gives two P openings with one extent; R4 renames both, and each instance pairs by inclusion ordinal as today.
- **The remaining side.** Unedited `legacy` openings keep mapping to `legacy`. If none remains, `legacy` has one
  side and no P′ namespace of that name; text that still says `legacy::` is then a new error of P′.

### 2.5 I-sig
- Types, templates, values, overload sets: unchanged and spelling-blind. `legacy::C` and `acme::C` are
  `Record(C)` and `Record(forward(C))`; the nested-name-specifier as written is not part of the comparison.
- **Namespace referents.** The existential test ("some mapped opening of `e` lands in `e′`") cannot tell the sides
  of a split namespace apart (*run*: C8, with one of two `legacy` openings gone a `using namespace legacy;`, an alias
  and a using-declaration all stay mapped; correct today because no split can be mapped, wrong once it can).
  New rule: the nominee of a `UsingDirective`, the target of a `NamespaceAlias` and the qualifier namespace of a
  `Using` correspond iff the P′ namespace is `ns_sides(n)` at the **expected side** (T2). Elsewhere in a signature
  (a namespace inside a dependent nested-name-specifier) any side corresponds: the entity named after it is
  compared in its own right.
- **Retargeted `Using`.** The target-set comparison is restricted to the P targets declared in segments of the
  expected side; those must map one-to-one onto the P′ targets. A P `UsingShadow` whose target is on the other
  side is unmapped with the new closed reason `RetargetedAway`.
- A mismatch is `SignatureChanged` (a finding), as for every other I-sig failure.

## 3. Partial re-homes
The exact path does not need the namespace view's "partial move" refusal: that rule exists because the view pastes
and predicts. Here P′ is parsed, and the question is only whether every bad split is visible. *Run* with clang 19
and kiln unless noted; both agree on each.

| case | P′ | seen by |
|---|---|---|
| ol1 split: class `Moved`, out-of-line members `Stays` | ill-formed (`C` undeclared in `legacy`; clang 19 gives 5 errors, kiln 2) | new errors, attributed to `C::m` and `C::v` (WP-4067) |
| OL2: the same, with `using acme::C;` added in `legacy` | ill-formed (namespace does not enclose the class) | new errors |
| SP1: primary template `Moved`, explicit or partial specialization `Stays` (with or without a using-declaration) | ill-formed (not in an enclosing namespace) | new errors |
| FR1: class `Moved` with `friend int peek(const C&); friend struct D;`, `peek` and `D` `Stays`, parameter respelled | **well-formed**; friendship silently gone, `acme::peek` and `acme::D` are new hidden entities | I-entity (non-namespace): `peek` and `D` each split into two P′ groups, every declaration of both unmapped |
| EC1: `extern "C"` function declared on both sides | well-formed, one function ([dcl.link]) | maps if P′ keeps one group, else unmapped by I-entity; no symbol changes |
| UD1: `using namespace legacy;` kept while one overload moves | **well-formed**, `g()` goes from 2 to 1 | row verdict `Changed` (selection); the directive itself maps at `Stays` |
| ADL1: argument type `Moved`, the function ADL found `Stays` | **well-formed**, `g()` goes from 1 to 2 | row verdict `Changed` (selection) |
| ol1 together, ip1, ip2 | well-formed, same values | all mapped, rows `Same` |

Decision for ol1: no static rule, no special reason. The split is reported as P′'s own errors; once WP-4067 lands
they name the declarations (`C::m`, `C::v`) whose opening has to change sides, which is what the client's loop
needs. Until then it is today's `InvalidMove` with the first message.

Linkage-specifications: a rename is unaffected (I-sig compares the effective language linkage). A wrap cannot cross
one (W2). Symbol names are outside the map altogether: every entity of the `Moved` side mangles differently, and
whether other translation units agree is not a per-unit verdict.

## 4. Stage H conditions (WP-4066)
### 4.1 Row correspondence under in-place edits
- Kept rows pair by the piecewise shift. A row inside a renamed opening keeps its token.
- A replacement of exactly one identifier by exactly one identifier (a renamed header token, `legacy` to `acme` in a
  qualifier) keeps the row: the P row at the old token pairs with the P′ row at the new one and is a **respelled**
  row.
- Any other qualifier edit: its P rows are `RemovedByEdit`, its P′ rows `InsertedByEdit`, and the row of the name
  it qualifies is a **requalified** row (ns-view-requal.md §6 conditions 2 and 3).

### 4.2 (a) Namespace rows and sides
- A row whose P entity is a namespace `n` (a qualifier component, a reopening's name, kept or respelled) is `Same`
  iff its P′ entity is the P′ namespace of **some** side of `n`. The side found is recorded in the verdict. A
  qualifier is only a route; the name after it has its own row and its own strict verdict.
- A using-directive's nominee row, a namespace alias's target row and a using-declarator's row are `Same` iff they
  find the **expected side** of §2.5, the same function the certifier uses. For the using-declarator the found set
  must equal the image of the P found set restricted to that side.
- Both hold for namespaces nested under the renamed header through inherited tags (j1's `legacy::x`).

### 4.3 (b) Selection of kept rows
For a row kind that records a selection, a kept or respelled row is `Same` iff all four agree: the found set
(as images), the selected entity, the **candidate kind** (plain, rewritten, rewritten and reversed; §18.13.3), and
the **using-declaration found through** (`found` is a `UsingShadow` on both sides and the shadows correspond, or on
neither). `Changed` carries a bit set saying which differ: `FoundSet | Selected | CandidateKind | FoundThrough`.
A requalified row compares found set and selected entity only (its route differs by construction).

Probe V2A-u (*run*: both units accepted by clang 19 and kiln with the same value; kiln's P rows shown):
```cpp
namespace legacy { constexpr int f(int) { return 1; } }
namespace app { using legacy::f; }
namespace app { constexpr int g() { return f(1); } }     // row f: -> legacy::f, found = app::f (the shadow)
static_assert(app::g() == 1);
```
Edit: the third opening's `app` becomes `legacy`, and `app::g` in the assertion becomes `legacy::g`. P′ row `f`:
`-> legacy::f`, no `found`. Same selected entity, same value, every declaration mapped. Verdict: `Changed`
(`FoundThrough`). The respelled `app` rows (the header and the qualifier in the assertion) find the `Moved`
side of `app`, and the row `g` finds the image of `g`: all `Same`.

Probe V2A-r (*run*, same compilers):
```cpp
namespace legacy { struct A { constexpr bool operator==(const A&) const { return true; } }; }
namespace other { constexpr bool operator!=(const legacy::A&, const legacy::A&) { return true; } }
namespace user { constexpr bool t(legacy::A a, legacy::A b) { return a != b; } }   // row !=: A::operator==, rewritten
```
Edit: `other` becomes `legacy`. P′ row `!=`: `legacy::operator!=`, plain, found by ADL. `t` goes from `false` to
`true`. Verdict: `Changed` (`Selected | CandidateKind`). A kind change with the same selected function was not
constructed (see §8).

### 4.4 (c) The verdict record
Built inside `run_exact_path` when `ExactPathEdit`'s caller asks for it, returned in the report, and valid after
everything of P′ is dropped. Plain owned data, `Send`, no P′ identifier anywhere in it.
```rust
pub struct RowVerdicts {
    pub edit: EditDigest,             // 128 bits: P's identity and the exact edit judged (§4.5)
    pub by_p_row: Vec<u8>,            // one byte per P written-reference row, indexed by row id
    pub changed: Vec<ChangedRow>,     // sorted by p_row; only rows whose verdict is Changed
    pub p_prime_only: Vec<NewRow>,    // P′ rows with no P row: InsertedByEdit, or Unmappable on the P′ side
    pub targets: Vec<Target>,         // arena for `changed`
    pub names: String,                // arena for targets that have no pre-image
    pub counts: VerdictCounts,        // per closed value, plus the "not covered" count of §18.15.2
}
pub struct ChangedRow { pub p_row: u32, pub what: u8, pub p: (u32, u32), pub p_prime: (u32, u32) }  // target ranges
pub struct NewRow { pub file: u32, pub offset: u32, pub len: u32, pub class: u8 }   // P′ file text position
pub enum Target { PreImage { decl: DeclId, kind: u8, through: Option<DeclId> },     // P ids
                  New { file: u32, offset: u32, decl_kind: u8, name: (u32, u32) } } // P′ name token, qualified name
```
- Byte layout of `by_p_row`: low 3 bits the verdict (`Same`, `Changed`, `Unmappable`, `RemovedByEdit`, `Vanished`),
  high 5 bits the closed reason for `Unmappable` (`SelectionNotRecorded`, edited scope, macro-made scope,
  instantiation arguments unmapped, ...), or for `Same` on a namespace row the side found.
- Totality: every P row has its byte; every P′ row is either the pair of a P row (its position follows from the P
  row's and the edit) or an entry of `p_prime_only`.
- A P′ target with a pre-image is given as that P declaration. One without (inserted or unmapped) is given by the
  file position of its name token in P′ text, its kind and its qualified name. `file` indexes the report's file
  list (file identities), not a source manager.
- Size: one byte per row plus the exceptions. A unit with two million rows and a thousand changed ones holds about
  2 MB, against P′'s tables in the hundreds.
- The lookup helpers of `ExactPathUnit` still need P′ alive and stay inside the closure. A client that only wants
  the table passes no closure work and keeps one P′ alive per worker only for the duration of the call.

### 4.5 A verdict belongs to one edit
`EditDigest` covers P's identity (the configuration digest and the content digests of the loaded files) and the
canonical serialization of the whole `ExactPathEdit`: every replacement, move, in-place item, retarget and the
floor. It is stored in `RowVerdicts` and in `DeclMap`, and `ExactPathEdit::digest(&ExactPathConfig)` computes it
without running anything. **A map or a verdict is a statement about P plus exactly that edit.** A subset is a
different edit and is unjudged: in the client's j1, the judged edit retargets `namespace L = legacy::x;` and the row
`L::T` is `Same`; emitted without the alias edit, the same text is ill-formed. Kiln cannot see what is emitted; it
gives the client the value to compare.

## 5. Holes in the current exact path
None is unsound: each loses a mapping or a report, none gives a wrong one.
- **A. Namespace owners are compared through the first-declaring opening.** A reopened nested namespace's context
  is the opening of its parent in which the namespace was *first* declared, and I-owner compares that declaration
  id. Whenever the first opening changes, every other opening and all its members become `OwnerUnmapped`.
  *Run*: H10 `namespace A { namespace U { int a; } } namespace A { namespace U { int b; } }`, first `U` deleted: the
  second `U` and `b` are `OwnerUnmapped`. H11 `namespace A { struct pad; } namespace A { namespace U { int b; } }`,
  ` namespace U {}` inserted after `pad;`: the same. Classes and enumerations are not affected (H12). In-place needs
  this fixed first: in j1 the surviving `legacy::x` opening becomes the first one. Rule O-ns (§2.3) is the fix.
- **B. Edits in skipped text are silent.** *Run*: H6, `legacy` replaced inside `#if 0`: accepted, nothing reported.
  Right for this unit, invisible to the client. The report gains a count of replacements lying wholly in skipped
  groups (`unjudged_skipped_edits`); for a rename the dead twin of a live header is the usual case.
- **C. Any replacement inside a kept declaration unmaps it and its interiors** (*run*: C3, C6). By design today,
  but every row the client respells takes its declaration out of the map, so the mapped fraction of a real
  migration falls with the number of qualified uses. Rule Q (§2.2) is the fix, and I-sig then does real work:
  C6's `void k(decltype(N::a))` respelled to `N::b` must come out `SignatureChanged`, its neighbour whose body
  alone changed must map.
- Checked and sound: a wrap or a rename with no `in_place` block (r1, r2: every opening `ExtentChangedByEdit` or
  `NoCounterpart`, members `OwnerUnmapped`); a same-name reopening inserted between members (C4); a member wrapped
  in an inserted `extern "C" {` (`SignatureChanged`); a using-directive and a parameter type naming a
  namespace that an inserted inline namespace re-parents (H1: `ReferentUnmapped`); a macro-spelled header
  (`MacroExpansion`).

## 6. Plan
Each package is one PR and testable alone. "Exact path" is PR #1076 on main; "stage H" is the projection of
WP-3994 with the client's seven conditions.

| package | content | needs |
|---|---|---|
| P1 | rule O-ns: namespace owner by entity (hole A); count of skipped-text edits (hole B) | exact path |
| P2 | rule Q: qualifier edits in kept declarations, piecewise shift, replacement classification §1.5 (hole C); shares the shift with moved blocks that carry insertions | exact path |
| P3 | `in_place.renamed`: R1-R5, tags, renamed-header anchor, `ns_sides`, E1/E2, floor exemption, `in_place_replacements` (names), `EditDigest` | P1 |
| P4 | `in_place.wraps`: W1-W5, segments, segment owners, `DeclMap::segments`/`origin` | P3, PR #1092 |
| P5 | `in_place.retarget`: expected side in I-sig, retargeted `Using`, `RetargetedAway` | P3 (P2 for the edited text) |
| P6 = WP-4066 | (b) and (c) on stage H alone; (a) and §4.1 after P5 (two PRs if stage H lands first) | stage H, P5 |

Dependents, not packages of this note: WP-4067 (new-error attribution; cases e1 and ol1 split), WP-4045 (per-name
macro state; lifts `WrapHeaderMacro`), WP-4068 (which respelling to propose; rule Q certifies whatever it proposes).

### 6.1 Harness cases
Each is a unit, an edit and the expected map and verdicts; the differential oracle compares with a fresh parse of
P′. "All mapped" includes both openings mapping to openings of the namespace the edit creates.

| case | edit | expected | package |
|---|---|---|---|
| r1 | both `legacy` to `acme` | `mode`, `C`, `C::m`, `C::v` (both declarations each) mapped; `ns_sides(legacy) = [(Moved, acme)]`; the dead `mode` not judged | P3 |
| ip1 | middle opening renamed | all mapped; row `acme::f` in `k` `Same`; the same unit as cut and paste is `Changed` | P3, P6 |
| ip2 | rename with `#define`, `#ifdef`, `#include`, `#undef` between members | all mapped; D6 sequence equal | P3 |
| N1 | `namespace a::b { struct X {}; }`, `a` to `z` | both header declarations map (`a` to `z`, `b` to `z::b`), `X` mapped; a `path` of one name: `HeaderArity` | P3 |
| N3 | header `namespace legacy { extern int hx; }` included twice, renamed | both instances map, each `hx` to its own; an item on one instance is enough | P3 |
| M1 | `#define NS legacy` / `namespace NS { int c; }`, rename of `NS` or of `legacy` in the `#define` | `HeaderMacro` for the item; without an item the opening stays `MacroExpansion` | P3 |
| MG1 | rename onto a name that an inline namespace's member already has | the opening fails O-ns (S): unmapped, members `OwnerUnmapped` | P3 |
| ol1 together / split | both openings / the class's only | all mapped / refused with P′'s errors | P3 (WP-4067 for attribution) |
| r2 | header renamed, `B` wrapped | `A`, `B`, `D` mapped; `segments(legacy) = [acme₁, legacy, acme₂]`; `ns_sides(legacy) = [(Stays, legacy), (Moved, acme)]` | P4 |
| r2-chain | `namespace legacy { namespace x { struct T {}; struct T2 {}; } }`, `T2` wrapped | wrap text is `} }` + two headers each way; `legacy::x` has two sides | P4 |
| W1 | `namespace legacy { /*i1*/ ⏎ #ifdef X ⏎ struct A {}; /*i2*/ ⏎ #endif ⏎ struct B {}; }`, `A` wrapped with insertions at `i1`, `i2` | `WrapSplitsConditional` | P4 |
| W2 | wrap of `namespace [[deprecated]] legacy` reopened without the attribute; wrap offset inside `#if 0` | `WrapText`; `WrapPlacement(SkippedGroup)` | P4 |
| j1 | first opening renamed, alias retargeted and respelled | alias mapped at `Moved`; row `L::T` `Same`; without the retarget entry: alias `SignatureChanged`; without the alias edit: a different digest and a refused P′ | P5, P6 |
| UD1, ADL1 | §3 | all mapped; the call row `Changed` | P6 |
| FR1 | §3 | `peek`, `D` unmapped by I-entity | P3 |
| C3, C6 | qualifier edits in a parameter, a body, a `decltype` | mapped, mapped, `SignatureChanged` | P2 |
| H10, H11 | §5 A | second opening and its members mapped | P1 |
| V2A-u, V2A-r | §4.3 | `Changed` with the stated bits | P6 |
| e1 | (dependent) | two errors attributed to `k1` and `k3`, `k2` not named | WP-4067 |

## 7. Contract changes for the client
Against the proposed `InPlaceMove { renamed: &[(DeclId, &[Symbol])], wraps: &[WrapRun], retarget: &[(DeclId, Side)] }`:
1. **Names are strings, not `Symbol`s.** P's interner is shared read-only between workers and need not hold the new
   name.
2. **`renamed.opening` is the innermost declaration of the header; `path` has one name per header component.**
   A path of a different length is refused (`HeaderArity`) until asked for.
3. **`WrapRun` keeps its fields; its meaning is fixed by §1.3:** the run stays, the wrap closes and reopens the
   whole chain up to the outermost renamed header, and the two insertions must be in `file_edits` at admissible
   member boundaries of one conditional group. A header with a macro in it cannot be wrapped yet.
4. **`Side` is `NsSide { Stays, Moved }`, and one namespace has at most one `Moved` side per edit.** A retarget is
   needed only to name `Moved` of a namespace that has both; otherwise the default applies (§1.4 T2).
5. **The bytes stay the client's.** The block is checked against `file_edits`, not applied. A helper derives them.
6. **`forward` stays one-to-one.** A wrapped opening maps to its first segment; the rest are `segments`. A namespace
   is compared through `ns_sides` / `ns_pre_images`, never through `pre_image` of one opening.
7. **New closed values:** `ExactPathError::InPlace(InPlaceViolation)` with the reasons of §1;
   `UnmappedReason::RetargetedAway`; the `Changed` bit set; the report's `unjudged_skipped_edits`.
8. **Qualifier edits no longer unmap a kept declaration** (rule Q). Mapped fractions rise; `SignatureChanged`
   becomes reachable for kept declarations whose signature the client respelled wrongly.
9. **In-place items are exempt from `paste_floor`.**
10. **The verdict table names P′-only targets by text position, kind and qualified name**, never by a P′
    identifier, and carries `EditDigest`. The annotated lookup helpers remain closure-only.
11. **A re-homed namespace may join a resident one without being asked** (E2). The client reads the join from
    `ns_pre_images`; the entities inside are protected by the unchanged I-entity.

## 8. Not verified
- Nothing here is implemented. The probes establish today's behaviour and what P′ is; the expected maps of §6.1
  are the design's claims.
- That tags and E1/E2 are enough was argued, not proved: no induction over translation order like the tag-set
  invariant's was written. The risk is in (S) of rule O-ns with using-directives and inline sets on both sides.
- Stage H does not exist at the PR head. §4 assumes its row correspondence and its closed values as the client's
  conditions state them; the record of §4.4 is a proposal to that package, not a fit to code.
- A kept row whose candidate kind changes while the selected function stays the same was not constructed. Under
  re-homing the conversions that decide plain against reversed do not change, so the `CandidateKind` bit may only
  ever appear together with `Selected`. It is cheap to compare and stays in the rule.
- EC1: whether kiln keeps one redeclaration group for a C-linkage function declared in two namespaces was not
  inspected; both outcomes are safe.
- Not run: a wrap in a header entered twice inside its guard; a header with `export`; C++20 module units (an
  `export namespace` renamed in an interface changes what importers see, which no per-unit verdict covers); a
  rename whose new name is a macro at that point; `__LINE__` uses after a wrap insertion that adds lines.
- Cost was not measured. Expected: R/W checks are a raw lex of the touched headers and gaps; tags are one pass over
  namespace openings; the side rule adds one table lookup per namespace referent.
- Whether the moved-block piecewise shift already exists on the exact path's later stages was not checked; P2 is
  written as if it does not.
