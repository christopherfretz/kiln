# WP-4065 addendum: `in_place` as a segment list per opening

Addendum to `docs/design/ns-rehome.md` ("the note"). It replaces the note's §1.1-§1.3 and restates the parts of
§2, §6 and §7 that follow from them. Everything else in the note stands. Packages P3 and P4 have not started, so
nothing here is a migration. Probes marked *run* were compiled with clang 19 (`-std=c++26`), each with assertions
on the namespace every member ends up in. Nothing lands from this addendum.

## 0. Decisions
- **Form.** `in_place` takes, for each edited opening, an ordered list of segments: a member range and a side.
  `renamed` and `wraps` are removed, not kept as sugar: a renamed opening is a list of one `Moved` segment, and a
  wrap is a list of three.
- **A side is absolute.** `Stays` means every namespace on the lexical chain has its P name. `Moved` means every
  one has its declared moved name. A boundary between two segments is ONE insertion that closes the chain and
  reopens it with the next side's names. The header's own name is the side of segment 0.
- **Nesting is restriction.** The list of a nested opening is its parent's list restricted to its extent. A
  boundary inside a nested opening appears in the list of every opening of its chain, so each opening's list is
  exactly its sequence of P′ openings.
- **Other configurations.** The note's W4 becomes a parity rule over conditional groups (B5). For the edits the
  old form could express it accepts exactly what W4 accepted.
- **Certification and stage H do not change.** Tags are derived from sides; E1, E2, O-ns, the expected side and
  the row verdicts read tags as before. The side table becomes the declared list, index for index.
- **Packages.** P3 and P4 stay two PRs, with the input type moved wholly into P3.

## 1. Input form
```rust
pub struct InPlaceMove { pub openings: Vec<OpeningSegments>, pub retarget: Vec<Retarget> }
pub struct OpeningSegments {
    pub opening: DeclId,          // innermost declaration of the header
    pub moved: Vec<String>,       // the header's names on the Moved side, outermost first; empty: P's names
    pub segments: Vec<Segment>,   // in source order
}
pub struct Segment { pub side: NsSide, pub members: Option<(DeclId, DeclId)> }   // first, last; None: no member
```
`Retarget` and `NsSide` are the note's. Every identifier is a P identifier.

### 1.1 Terms (replaces §1.1 of the note)
- **Header**, and the declarations a header makes: as in the note. An entry names the innermost one.
- The **members** of an opening are the declarations whose lexical parent it is and that have an extent between
  its braces, in the file and instance of both braces. An implicit declaration goes with the member that made it.
- A header is **targeted** when an entry gives it a `moved` name that differs from P's in some component. The
  **root** of an opening is the outermost targeted header on its lexical chain, itself included. Its **chain** is
  the headers from its root down to its own.
- A **listed** opening has an entry. An unlisted opening is one segment with the side of the parent segment that
  holds it; above every root there are no sides.
- The **tag** of a segment: empty for `Stays`; for `Moved`, the pairs (P namespace, moved name) of the chain
  components whose name differs, outermost first. Side, `ns_sides` and `TooManySides` are then the note's.
- A **boundary** is the place between two consecutive segments of a list. It is **carried** when the `last` of
  the one and the `first` of the next are the same nested opening (the boundary is inside it), else **own**.

### 1.2 The list (S)
S1. `opening` is a `Namespace` declaration of P with an extent, written in a file, the innermost of its header
    (`NotAnOpening`). One entry per opening (`DuplicateOpening`). `segments` is not empty. If some segment is
    `Moved`, the opening has a root (`NoMovedName`, was `WrapWithoutRename`).
S2. `first` and `last` of a range are members of `opening`, in that order (`SegmentRange`).
S3. Read in order, the ranges give the members of `opening` in order, each once. One exception: a listed nested
    opening may be the `last` of one segment and the `first` of the next, any number of times in a row
    (`SegmentCover`).
S4. **Normal form.** Adjacent segments of one side are merged, at every level, before any other rule; a member
    shared by the two counts once. Indices everywhere (rules, side table, digest) are of the normal form.
S5. **Empty segments are allowed**, anywhere in a list. A segment that is empty in this configuration can hold
    members in another one (SD1), and the client writes one edit for all of them. An empty segment lies in the gap
    between its neighbours' members.
S6. An entry whose normal form is one `Stays` segment declares nothing and is ignored.

### 1.3 The header (restates R1-R5)
H1. `moved` is empty or has one identifier per header component (`HeaderArity`), each a non-keyword identifier
    (`NotAnIdentifier`). A component of an unnamed header keeps no name: its entry has an empty `moved`
    (`UnnamedOpening`).
H2. If segment 0 is `Moved`: each component whose name differs has its name token spelled in the file, outside
    every macro invocation and argument (`HeaderMacro`), and `file_edits` holds exactly one replacement of that
    token by the moved name. No other replacement touches the header. If segment 0 is `Stays`, no replacement
    touches the header at all (`EditMismatch` in both cases).
H3. Several instances (R4): an entry of one segment covers every `Namespace` declaration with the same file and
    extent, as before (`InstanceConflict`). An entry with a boundary cannot be in that position: B2 refuses the
    offset.
H4. Inline, `export`, attributes carry over as untouched tokens (R5).

### 1.4 Boundaries (restates W1-W5)
B1. **One insertion per own boundary, none per carried one.** The gap of an own boundary runs from the last
    member before it (through any empty segments; else the opening's `{`) to the first member after it (else its
    `}`). `file_edits` holds, in that gap, exactly as many insertions as the list has own boundaries there, at
    distinct offsets, paired in order (`EditMismatch`).
B2. Each offset passes `placement_admissible` with `Placement.opening == opening` and `prev`/`next` the gap's
    members (`BoundaryPlacement(PlacementReason)`, was `WrapPlacement`). So a boundary is never in a skipped
    group, a macro invocation, a comment or a directive, never in a file entered twice outside its guard, and
    never across a linkage-specification or `export` block.
B3. The inserted text lexes, comments and white space aside, to exactly: one `}` per header of the chain, then
    the chain's headers outermost first, each P's tokens with the names of the **next** segment's side: P's names
    for `Stays`, the moved names for `Moved` (`BoundaryText`, was `WrapText`). A header of several components is
    one header: one `}`.
B4. No chain header of an opening with an own boundary contains a macro invocation (`BoundaryHeaderMacro`, was
    `WrapHeaderMacro`; counted per file as the client asked; lifted by WP-4045).
B5. **Parity in conditional groups.** For every conditional group that holds a boundary insertion and does not
    hold the root's whole extent, the number of boundary insertions of that root inside it, nested groups and
    nested openings included, is even (`BoundaryConditional`, was `WrapSplitsConditional`). `cond_at` and
    `enclosing` give the groups.
    Why: every insertion is brace-neutral, so a configuration that skips the group still parses. It reads the
    text after the group with the side that was in force before it. With an even count that is the declared side;
    with an odd count it is the other one, without an error (*run*, SC1: `B` is in `acme` with `X`, in `legacy`
    without). A group that holds the whole root skips the opening with its boundaries; an include guard is the
    usual case, and it must not count.
    For a list the old form could give, B5 is W4: a run has two insertions, and "every group holds none or both"
    is "the same innermost group". Lists with several runs gain SC3, which W4 refused.
The note's W5 (an empty opening of the other side at the start or the end) is no longer forced by the form. A
client that wants it writes an empty segment.

### 1.5 Nesting (N)
N1. Let X be an opening strictly below its root, and O its parent. The segments of O that contain X are as many
    as X has segments, and have the same sides in the same order. So segment 0 of X has the side of the O segment
    that holds its header, and X is straddled (S3) once per boundary of X. An unlisted O counts as its one
    segment. A violation is `NestedSides`.
N2. It follows that an opening with a boundary inside it, at any depth, is listed, up to the root; that the
    root's list holds every boundary of its extent; and that a boundary is own in exactly one list, the innermost.
N3. A root's segment 0 is free. A root may end on either side: nothing is restated above it.

The three cases:
- **A header of several components** (`namespace legacy::detail {`). The entry names `detail`. Each outer
  component is the declaration of another namespace with the same extent and one member; it takes the same
  segments and is not listed by itself. `moved` names all components. A boundary in the body is `}` and the
  whole header again (*run*, SN4).
- **An inner opening under a `Moved` segment.** Unlisted: it has that segment's tag, whole. Listed: its segment 0
  is `Moved`; a `Stays` segment in it closes the chain to the root and reopens it with P's names. If its last
  segment is `Stays`, the parent's next segment starts inside it and is `Stays` too (*run*, SN1): nothing is
  inserted after its `}`, and no empty opening is left behind. To come back the client declares a third segment
  (SN2).
- **A nested namespace under a `Stays` segment.** The mirror image: empty tag when unlisted; when listed, segment
  0 is `Stays` and its header is untouched, and a `Moved` segment reopens the chain with the moved names (*run*,
  SN3). A nested header may have a moved name of its own (`legacy::x` to `acme::y`, *run* SN5); it applies in
  `Moved` segments only.

**Tag of each segment:** by §1.1, from its side and its chain alone. **Chain of a boundary:** root to the opening
that owns it. **`TooManySides`** keeps its definition (segments of one namespace with more than one non-empty
tag). Inside one root's extent it cannot fire any more, since there are two sides and one moved name per header.
It remains for two entries: openings of one namespace with different `moved` names, or one namespace reached
under different roots. What the old form could say and this one cannot: a renamed inner header inside a stay run
(`legacy::x` to `legacy::y` while `legacy` moves elsewhere in the same opening). That was a third side.

### 1.6 Given or derived (§1.7 of the note)
Unchanged: given and checked. `in_place_replacements` returns the name replacements of H2 and, for each own
boundary and an offset the caller passes, the text of B3.

## 2. Certification and stage H
What changes is where tags and segments come from. The rules that read them do not change.

| place in the note | change |
|---|---|
| §0 "Edit shape" | "a renamed opening, a wrap" becomes "the segments of an opening" |
| §1 type block | `InPlaceMove`, `OpeningSegments`, `Segment` as above; `RenamedOpening`, `WrapRun` removed |
| §1.1, §1.2, §1.3 | replaced by §1.1-§1.5 here |
| §1.5 class 1 | "a declared name token (H2) or a boundary insertion (B1)" |
| §1.6 | "wrap text" becomes "boundary text"; the glued-directive case and the floor exemption are unchanged |
| §2.1 | a listed opening maps to its segment 0; `segments(opening) -> &[SegmentImage]` with `SegmentImage { side: NsSide, decl: DeclId, members: Option<(DeclId, DeclId)> }`, one per segment of the normal form, in order; `origin` unchanged |
| §2.2 renamed header | "header of a listed opening": bytes equal outside the tokens H2 replaced; the P′ name is the moved name iff segment 0 is `Moved`. End: its shifted `}`, or its own `}` in the first boundary insertion inside its extent |
| §2.2 segment `i > 0` | the P′ `Namespace` declarations made by the headers of the insertion of boundary `i-1` (an own boundary of the opening or of an opening nested in it): one per chain component. Name: by the segment's side |
| §2.3 (L) | for segment `j` of a nested opening, the expected lexical parent is the image of the parent segment N1 pairs it with |
| §2.4 | "under a renamed header" becomes "in a `Moved` segment"; E1, E2 and inheritance unchanged |
| §3 | "a wrap cannot cross one (W2)" becomes "a boundary (B2)" |
| §4.5 | the digest serializes the normal form of every entry |
| §6 P3, P4; §6.1 r2, r2-chain, W1, W2, N1 | §3 and §4 here |
| §7 items 2, 3, 6, 7 | §5 here |

Not changed: §1.4 (retarget), §2.3 (S), §2.5, §4.1-§4.4, §5.
- **I-anchor needs no new idea.** A boundary insertion makes P′ openings at token offsets B3 fixed, exactly as a
  wrap insertion did. A carried boundary of an outer opening is the same insertion seen from further out.
- **I-owner.** A member's expected owner is the image of the segment that lists it. A straddled nested opening is
  owned segment by segment (the row above).
- **E1/E2.** In SG1 `legacy` has the tags `[]` and `[(legacy, acme)]`: two sides, one P′ namespace each, the
  second joining a resident `acme` if there is one. Same as the note's r2.
- **Stage H.** §4.2 asks for the side a row's namespace was found on and for the expected side. Both come from
  `ns_sides`, which is built from tags. A declaration's side is the side of the segment that lists it, or its
  nearest listed ancestor: the client reads that from its own list, and `segments` returns the same list with the
  P′ opening of each entry. That is the client's condition (6), by equality instead of by reconstruction.

## 3. Packages
| package | content | needs |
|---|---|---|
| P3 | the whole input type; S1-S6 and the normal form; H1-H4; tags from sides; header anchor; `ns_sides`; E1/E2; floor exemption; `in_place_replacements` (names); `EditDigest`. Accepts entries of one segment. An entry of more is refused with `SegmentsNotYet`, a reason P4 deletes | P1 |
| P4 | B1-B5, N1-N3; boundary anchors; segment owners; `DeclMap::segments`/`origin`; `in_place_replacements` (boundary text) | P3, the placement query |

- **Not merged.** The first migration is a plain rename (one `Moved` segment per opening) and P3 is on the
  client's critical path; merging would put the boundary and nesting rules in front of it. What moves is the type:
  it lands complete in P3, so P4 changes no signature and the client can write its lists against P3.
- **Cost.** P3: about a tenth more (S rules and the normal form). P4: about the same as before. B1 is simpler
  than the paired insertions of W2; `WrapOverlap` is gone (a partition cannot overlap); N1 and B5 are new, each a
  walk over the lists. P5 and P6 are untouched.
- `HeaderArity` stays closed and counted, and the depth change stays the later widening the client put on the
  plan: under this form it is a `moved` of another length, and B3 already copies whole headers.

## 4. Probes and harness cases
P for SG: `namespace legacy { struct A {}; struct B {}; struct C {}; struct D {}; }` (as many members as the row
uses). P for SN: `namespace legacy { struct A {}; namespace x { struct T {}; struct T2 {}; struct T3 {}; }
struct B {}; }`. `moved` is `[acme]` on `legacy` unless stated. A list is written `[range: side]`; `x|` and `|x`
are the two halves of a straddled `x`. *Run*: P′ accepted by clang 19, every member in the stated namespace.

| case | lists | P′ (the insertions in brackets) | expected | |
|---|---|---|---|---|
| SG1 header kept, tail moved | `[A..B: S][C..D: M]` | `namespace legacy { A B [} namespace acme {] C D }` | all mapped; `segments(legacy) = [(S, legacy), (M, acme)]`; header untouched | *run* |
| SG2 reverse | `[A..B: M][C..D: S]` | `namespace acme { A B [} namespace legacy {] C D }` | all mapped; header renamed | *run* |
| SG3 three segments | `[A: S][B: M][C: S]` | `namespace legacy { A [} namespace acme {] B [} namespace legacy {] C }` | all mapped; three segments, two sides | *run* |
| r2 (the note's) | `[A: M][B: S][D: M]` | the note's wrap | as the note; `segments` now carries sides | *run* (SG3 mirrored) |
| SN1 nested, tail stays | `legacy: [A..x|: M][|x..B: S]`, `x: [T: M][T2..T3: S]` | `namespace acme { A namespace x { T [} } namespace legacy { namespace x {] T2 T3 } B }` | all mapped; `legacy` and `legacy::x` have two segments each from one insertion; `B` in `legacy` | *run* |
| SN2 nested, comes back | `legacy: [A..x|: M][|x|: S][|x..B: M]`, `x: [T: M][T2: S][T3: M]` | two insertions inside `x`, each `} }` and two headers | all mapped; three segments each; `B` in `acme` | *run* |
| SN3 nested under `Stays` | `legacy: [A..x|: S][|x..B: M]`, `x: [T: S][T2..T3: M]` | `namespace legacy { A namespace x { T [} } namespace acme { namespace x {] T2 T3 } B }` | all mapped | *run* |
| SN4 header of two components | P `namespace legacy::detail { T T2 }`, `moved [acme, detail]`, `[T: S][T2: M]` | `namespace legacy::detail { T [} namespace acme::detail {] T2 }` | both header declarations have two segments | *run* |
| SN5 inner moved name | SN3 with `moved [y]` on `x` | `... [} } namespace acme { namespace y {] T2 ...` | `ns_sides(legacy::x) = [(S, legacy::x), (M, acme::y)]` | *run* |
| SN6 parent above the root | P `namespace company { namespace legacy { A B } }`, `[A: S][B: M]` | `[} namespace acme {]`: `company` is not closed | `company` has one segment and no entry | *run* |
| SD1 dead tail | P `namespace legacy { A ⏎ #ifdef NDEBUG ⏎ struct mode {}; ⏎ #endif ⏎ }`, `[A: S][none: M]`, insertion before the `#ifdef` | `namespace legacy { A [} namespace acme {] ... }` | all mapped; segment 1 empty here; with `NDEBUG` `mode` is in `acme` | *run*, both ways |
| SC2 two boundaries in one group | `[A: S][M: M][B: S]`, judged with `X`; both insertions and `M` inside `#ifdef X` | | accepted (B5: two); `B` in `legacy` both ways | *run*, both ways |
| SC3 inner pair in a group | `[A: S][M1..M2: M][B: S]` plus a `Stays` segment made inside `#ifdef X` between `M1` and `M2` | | accepted (B5: none or two per group); W4 refused it | *run*, both ways |
| r2-chain (the note's) | `x: [T: M][T2: S]`, `legacy: [x|: M][|x: S]` | one insertion, `} }` and two headers | no trailing empty opening any more | *run* (SN1) |

Also *run*, as chain headers: an unnamed namespace, an inline namespace, a header with an attribute (each
reopened from its copied tokens and accepted).

One error per closed reason of the new form. These are checks of the list against P and the bytes; where P′
itself is accepted, the row says so, because that is the case the rule exists for.

| case | input | verdict |
|---|---|---|
| SE1 | SG1 with two entries for the opening | `DuplicateOpening` |
| SE2 | SG1 with `[B..A: S]...`, or a `first` that is a member of `x` | `SegmentRange` |
| SE3 | SG3 with `[A: S][C: M]` (`B` in no segment); a straddle of an unlisted `x` | `SegmentCover` |
| SE4 | SG1 with an empty `moved` and no targeted header above | `NoMovedName` |
| SE5 | SN1's bytes with `legacy: [A..B: M]` (P′ accepted, `B` is in `legacy`, the list says `acme`); `x: [T: S]...` under a `Moved` parent segment | `NestedSides` |
| SE6 | SG1's list with the insertion spelled `} namespace legacy {` (P′ accepted, nothing moves) | `BoundaryText` |
| SE7 | SG1's insertion inside `B`'s braces, or inside `#if 0` | `BoundaryPlacement(NotMemberBoundary)`, `(SkippedGroup)` |
| SE8 | SG1 on `namespace ATTR legacy {` | `BoundaryHeaderMacro` |
| SC1 | SG1 with the insertion inside `#ifdef X` (*run*: accepted both ways, `B` changes namespace) | `BoundaryConditional` |
| SE9 | SG1's list with two insertions in the gap, or none | `EditMismatch` |
| SE10 | (until P4) any list of two segments | `SegmentsNotYet` |

The note's W1 is SC1 with a second insertion outside the group (still refused: one in the group). Its W2 is SE6
with the attribute dropped, and SE7.

## 5. Contract changes for the client (against §7 of the note)
2. **One entry per edited header, naming its innermost declaration.** `moved` has one name per header component,
   or is empty. The header is renamed iff segment 0 is `Moved`.
3. **`WrapRun` is gone.** A boundary is one insertion in `file_edits`, between the two members the list puts on
   each side of it, with the text of B3. Boundaries of one root come in pairs inside any conditional group that
   does not hold the whole root opening.
6. **`segments(opening)` is the client's list in normal form**, with the P′ opening of each segment. `forward`
   still maps the opening to segment 0.
7. **Closed reasons.** Removed: `WrapRun`, `WrapWithoutRename`, `WrapOverlap`, `WrapPlacement`, `WrapText`,
   `WrapHeaderMacro`, `WrapSplitsConditional`. Added: `DuplicateOpening`, `SegmentRange`, `SegmentCover`,
   `NoMovedName`, `NestedSides`, `BoundaryPlacement(PlacementReason)`, `BoundaryText`, `BoundaryHeaderMacro`,
   `BoundaryConditional`, and `SegmentsNotYet` between P3 and P4.
12. **A split inside a nested namespace is listed at every level up to the root** (N1). A client that only
    splits root openings never writes a nested entry.
13. **Adjacent segments of one side are merged, not refused.** Indices are of the merged list.

## 6. Not verified
- Nothing here is implemented, and kiln was not run: every *run* is clang 19 on the after-edit text. The expected
  maps and reasons are the design's claims.
- B5 was argued (each insertion is brace-neutral; equal side and equal depth give equal chain names), and probed
  with three shapes. It was not proved for a group that starts before a root's header and ends inside its body;
  the rule counts such a group, which is the refusing direction.
- That N1 makes every opening's list equal to its sequence of P′ openings was checked by hand on SN1-SN5 only.
- A boundary inside an unnamed or an inline namespace is accepted by clang 19, but what its two halves mean for
  E1/E2 (two unnamed namespaces, one per side; an inline set on each side) was not worked through.
- Members made by a macro, and implicit declarations, in S3's member order: assumed to be what the placement
  query's `prev`/`next` report. Not checked against the code.
- Two boundaries of one gap at distinct offsets with only white space between them (an empty segment with no
  text of any configuration in it) are accepted by the rules; whether the client ever writes that is unknown.
- H3: an entry with boundaries in a header entered twice inside its guard was not run (as in the note).
- The cost split between P3 and P4 is an estimate.
