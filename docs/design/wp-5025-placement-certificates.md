# WP-5025 (KM-3) placement certificates: design note

**Problem.** `written_name`, `lex_written_name` and `member_declarator_class` refuse `InsideMacroInvocation` for any row
whose name is not file text. KM-3 certifies an edit whose bytes are one written run (argument text or a replacement
list): the boundary rules hold at the written site and at every landing of those bytes, or the row is refused whole.

**API** (`crates/kiln_driver/src/requal/landing.rs`, new). `pub fn placement_certificate(session, row, replaced: u8,
target: NsRef, rooted: bool) -> Result<PlacementCertificate, RequalReason>`; `PlacementCertificate { site: Written,
landings: Vec<Landing> }` (`site`: the bytes the edit rewrites); `Landing { at: Loc, exp: Option<ExpIx>, row:
Option<WrittenRefId>, before: Option<Before>, verdict: Result<(), RequalReason> }` (`before`: `None` when refused before
it was found); `Before { Site, Token { at: Loc, kind: TokKind }, Start }`; `admissible()`: every verdict `Ok`.
`RequalReason` gains `Landing(LandingReason)`. The three `respell_*admissible` (and `requal_admissible`) call it where
they refuse `InsideMacroInvocation` today (declarator entries: the unrooted form only; rooted/parenthesized forms keep
the refusal) and return the first refused verdict; file-text rows never build one. Memoized per `(site, replaced,
rooted, target)` in `RequalSession`, so every sibling row of one site gets the same certificate.

**Site.** The edit extent `E` (the insertion point or replaced root `::` through the first kept component), as received
at the queried row, goes through `PpRecord::written_range`: `Place::Arg`/`Place::Body` give the site, `File` keeps
today's path. `NoWritten::Mixed` (E straddles argument and body) stays `InsideMacroInvocation`; `Made` is `Pasted`,
`Directive` is `Directive`, `Regrouped`/`Unknown`/`NotAFile` are `Unrecorded`. Only E must be one run: in
`CLASS::op_begin()` with `CLASS` from an argument, inserting before `CLASS` touches argument text only.
**Landings.** `w` = the site's first written token. Argument text and plain body tokens: KM-1 `fates(sm, w)`, closed
world (F1), one entry per copy (per expansion for a body token), walked through every forward and pre-expansion. A
position KM-1 leaves empty (a `##` chain's plain first operand) uses KM-4 `carried(def, tok)`, one entry per expansion;
`Forwarded{x, a, first}` continues through KM-1 `fates_of_copy(first)` (exact mid-argument); `first: None` is `Empty`, a
copy with no fates `Unrecorded`. `Delivered` is a landing (KM-4: `first`, whatever `count`); any other answer refuses
it, named after the fate: `Stringized`, `Pasted`, `Dropped`, `Invoked`, `Directive`, `Unrecorded`, `Empty`.

**Predecessor** (exact, from the delivery log, never the file). KM-1 logs delivered runs `(first, last, n)` in delivery
order (one entry, white space only between tokens). Its lazy `FateIndex` gains `run_prev: Vec<Loc>` (per sorted run, the
previous run's `last` in delivery order; +4 bytes per run) and `PpRecord::delivered_before(sm, at) ->
Option<DeliveredBefore { Run, Token(Loc), Start }>` (the driver lexes the kind). Mid-run: `Site`, the token written just
before `w` in the same argument or replacement list (checked at the site). Run start: `Token`, the previous run's last
token, kind lexed at its spelling (scratch text for a made token): the body token before the parameter use, the previous
argument's last delivered token (past an empty one), the last token of a macro pre-expanded in the same argument, or,
first in the body, the token before the outermost invocation. `Start`: the unit's first delivered token. A directive
between them is no token; the parser saw the pair.
**Rules.** At the site, once (the bytes are shared): `TriviaInExtent` lexes the `site` bytes; `QualifierGlues` runs
`check_root_boundary` on the written neighbours (file lexing for `Arg`; for `Body` the previous replacement-list token,
none for body token 0, and a parameter use is left to the landings); `QualifierIsMacro` uses `macro_state_at(c, site)`.
`Body` site: an added component spelled like a parameter of `def`, `__VA_ARGS__` or `__VA_OPT__` is
`QualifierIsParameter`; `def` tied to another by `DefEnd::Replaced` or push/pop (either side) is `MacroRedefined`.
At each landing whose `before` is not `Site`: `QualifierGlues` with the adding table on `before.kind` whenever `rooted`
changes, minus the lexical cases (`:`/`::` spacing, merging on removal: the tokens are already separate), and always for
`::`, `.`, `->`, `~` or `template` before it (so an argument declarator-id after a body `::` refuses there);
`QualifierIsMacro(c)` with `macro_state_at(c, sm.expansion_loc(at))` (rescan ran at the outermost invocation).
`TriviaInExtent`: nothing (landing tokens are copies of the site's bytes).
**Landing row.** A lazy session map (received E start -> rows, same chain depth) gives the row starting at `at`. None:
`NoLandingRow`; its own E not `written_range` to the same `site`: `LandingDiffers`. That row runs the same query without
the certificate step (lookup at `at`'s expansion location; the qualified declaration frame found in token expansion
order inside that expansion, `decl_order::token_cmp`; a declaration token-before the name in that expansion named like a
component or the name, a using-directive or a still-open namespace is `EarlierInExpansion`: lookup cannot see it); its
refusal is the landing's verdict; a different returned path is `LandingDiffers` (one byte edit must suit every landing).
**Record.** `Full` needed (else `NoRecord`); `RESTORED`: `Restored`; `TRUNCATED`/`LOC_SPACE_EXHAUSTED`: `Unrecorded`.
**Cost.** Per query, lazy: `written_range` (O(levels)), one KM-1 walk or KM-4 query for `w`, O(log runs) per
predecessor, one memoized semantic query per landing. Once per session: `run_prev` (with KM-1's index), the row map
(O(rows in expansions)), the redefined set (O(defs)), declarations by expansion (O(decls)). None if record off.
**Edges.** E split over argument and body: `InsideMacroInvocation`. Object-like: body sites and chain positions only.
One gluing landing refuses the whole. At a file line start or after a directive, `before` is the last delivered
token. PCH-restored: refused. A name starting or ending in file text (`OWNER::get`) keeps today's path.
