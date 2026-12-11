# WP-5024 (KM-4) `PpRecord::carried`: design note

**API** (`crates/kiln_pp/src/record/carried.rs`): `carried(sm, def: DefIx, tok: u32) -> impl ExactSizeIterator<Item =
(ExpIx, Carried)>`, `carried_at(sm, def, tok, exp) -> Option<Carried>` (one entry, O(log n)), `carried_positions(def)`.
Positions are body indices (as in `body_tokens`): a parameter use (`param_uses`: plain, `#x`'s `x`, paste operand,
inside `__VA_OPT__`) or a plain `##` chain's first operand (`a` of `a ## b ## c`; `,` of `, ## __VA_ARGS__`). Another
`tok`, a definition never expanded, a `Structure` record: empty. Else one entry per `exps_of(def)`, in expansion order:
what became of the first token the position put into `e`'s result (what an insertion in front of it would precede).

**Nothing stored per expansion; derived.** The first token is:
- a parameter use: the copy at the lowest base among the source manager's `MacroArg` entries whose expansion point is
  `P = e.entry + def.rel[tok].lo` (`relocate` makes them for every substitution; KM-1's `copies` index has them).
  Raw (paste) and pre-expanded (plain) copies have their own `P`: a parameter used twice is two positions;
- a chain's plain first operand: its instance `e.entry + def.rel[tok].lo` in `e`'s `Body` entry.
One step of KM-1's walk from it, in `ctx_of(e)` (`PpRecord::step`), decides the answer:
- `Forwarded{x, a, first}`: collected as argument `a` of invocation `x` in that stream (`G(x)` in a body, an
  invocation opened before `e`), or left in `h`'s pre-expanded argument `a` when `e` ran inside it. The uses of that
  parameter in `x`'s definition answer for the argument (`carried_at`, one level at a time); `first` is the walked
  token, the position's copy in the argument (`G(1 + x)`: not the `1`), whose `fates_of_copy` is exact. `None` only
  means "no token in the argument", never "not recorded"; an empty position answers `Empty`, so today it is `Some`.
  `Dropped{x}`: no use takes the tokens (pre-expanded: no plain use). A `REGROUPED` `x`: `Unrecorded`;
- `Pasted{made}` / `Stringized{made}`: an operand of a made token (`ops`), or `#x` (`strs[(e, tok)]`, `""` too). A
  many-token `x ## y` starts with a copied, unjoined token (F3). The made token goes on in `fates_of_made`;
- `Invoked{exp}`: the name or `(`, `,`, `)` of an invocation in that stream, or a builtin's operand; also when rescan
  turns the position's own tokens into an invocation (`RAW(ID(2),)`; the received tokens come from `exp`). `_Pragma`'s
  string operand is `Directive`; a copy between a builtin's parentheses is found through its parameter's location;
- `Delivered{first, count}`: received at `first`, the first token the client receives from the position after rescan.
  `count` = tokens received from it: delivered runs in `P`'s entries and in every `MacroArg` entry spelled inside them,
  at any depth (copies a rescan invocation substituted: `RAW(p ID(2),)` counts `p` and `2`). A chain operand: 1;
- `Directive{exp}`: an `IN_DIRECTIVE` stream (`#if F(1)`), `exp` as KM-1's `origin`.
`Empty`: the position put nothing in: an empty argument (no entry; raw row empty or a plain use), an omitted variadic
(`VA_ELIDED`), a parameter in a taken `__VA_OPT__` with an empty argument. A paste use of a non-empty raw argument with
no entry is `Unrecorded`.
`Dropped{exp}`: an inserted token vanishes (`PpRecord::dropped`: an untaken `__VA_OPT__`, the GNU comma removed with
an elided `__VA_ARGS__`; or `forward`, above). `Unrecorded` only where data is missing: all under `LOC_SPACE_EXHAUSTED`/
`TRUNCATED`; a `REGROUPED` `e`, `va_taken == None`, a top-level token neither delivered nor consumed (a PCH prefix's).
Object-like macros have only chain positions, `Single` expansions none; painted copies are plain tokens.

**Cost.** Full scope only; nothing when the record is off. While recording, `FateLog::runs` becomes `(first, last,
ntoks)`, +4 bytes per delivered run, O(tokens delivered) (re-lexing would need an `Interner` and cannot tell copied
tokens from skipped bytes, `a E b`). KM-1's lazy `FateIndex` gains `by_spelling` (12 bytes per `MacroArg` entry).
Per expansion: O(log n + the position's descendant entries); `check_fates` is linear in the answers.

**PCH / BMI.** Nothing new is carried; the PCH format is unchanged (inputs are carried tables or KM-1's
`#[snap(skip)]` logs; the run count lives in the skipped `FateLog`). A prefix expansion whose first token was delivered
at PCH build is `Unrecorded`; made rows, restored argument entries and carried tables still answer. Never silent:
`snap_restore_record` sets `RESTORED` on a carried `Full` record (a known limit, spec/pp.md); a `FateLog::carry_only`
bit keeps KM-1's live-run lists closed for that cause alone. BMI unchanged: header units replay as source.

**Completeness (`check_fates`).** `FateCheck::carried: CarriedCheck { entries, unrecorded, mismatches: Vec<(DefIx, u32,
ExpIx)>, forward_dangling, forward_cycles }` covers every position of every expanded definition:
- C1: exactly one entry per expansion, in order;
- C2 (from `received`, independent of runs): a received `l` that is a position's first token (the lowest entry's
  base for `P`, or the instance) is exactly that entry's `Delivered{first: l}`, and no other answer has one;
- C3: `count` equals the number of received tokens whose spelling chain passes one of `P`'s entries;
- `Forwarded`'s `first` is the position's first token (`None` iff it has no copy) and lies in argument `a` of `x`;
- Forward chains: re-query each `Forwarded{x, a}` through the uses of `a` in `x`'s definition (looked up in the answers
  already computed, binary search on `x`: linear overall) until every answer is non-`Forwarded`. `x` or `a` out of
  range, no use, or no entry for `x` counts as dangling; a revisit counts as a cycle.
Tests assert all zero on gap-free units. The dump adds `carried <def-key> t<tok> exp <key> <carried>`, `carried-check`.
