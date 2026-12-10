# WP-5024 (KM-4) `PpRecord::carried`: design note

**API** (`crates/kiln_pp/src/record/carried.rs`): `carried(sm, def: DefIx, tok: u32) -> impl ExactSizeIterator<Item =
(ExpIx, Carried)>`, `carried_positions(def) -> Vec<u32>`. Positions are body indices (as in `body_tokens`): a parameter
use (`param_uses`: plain, `#x`'s `x`, paste operand, inside `__VA_OPT__`) or a plain token that is a `##` chain's first
operand (`a` of `a ## b ## c`, `b`/`c` only if parameters; `,` of `, ## __VA_ARGS__`). Another `tok`, a definition never
expanded, a `Structure` record: empty. Else exactly one entry per `exps_of(def)`, in expansion order: what became of the
first token the position put into `e`'s result (what an insertion in front of it would precede).

**Nothing stored per expansion; derived.** The first token is:
- a parameter use: the copy at the lowest base among the source manager's `MacroArg` entries whose expansion point is
  `P = e.entry + def.rel[tok].lo` (`relocate` makes them for every substitution; KM-1's `copies` index has them).
  Raw (paste) and pre-expanded (plain) copies each have their own `P`: a parameter used twice, or pasted and
  plain, is independent positions;
- a chain's plain first operand: its instance `e.entry + def.rel[tok].lo` in `e`'s `Body` entry.
One step of KM-1's walk from it, in `ctx_of(e)` (`PpRecord::step`), decides the answer:
- `Forwarded{x, a}`: collected as argument `a` of invocation `x` in that stream (`G(x)` in a body, an invocation
  opened before `e`), or left in `h`'s pre-expanded argument `a` when `e` ran inside it (`Forwarded{h, a}`).
  The uses of that parameter in `x`'s definition answer for it, one level at a time. `Dropped{x}` when no use takes
  the tokens (an unused parameter; for a pre-expanded argument, no plain use). `REGROUPED` `x`: `Unrecorded`;
- `Pasted{made}` / `Stringized{made}`: an operand of a made token (`ops`), or `#x` (`strs[(e, tok)]`, `""` too). A
  many-token `x ## y` starts with a copied, unjoined token (F3). The made token goes on in `fates_of_made`;
- `Invoked{exp}`: the name or `(`, `,`, `)` of an invocation in that stream, or a builtin's operand. It is also the
  answer when rescan turns the position's own tokens into an invocation (`RAW(ID(2),)`): no `first`/`count`; and
  the received tokens come from `exp`, whose positions answer for them. `_Pragma`'s string operand is `Directive`; a
  copy between a builtin's parentheses is found through its parameter's location (KM-1's lookup gains this too);
- `Delivered{first, count}`: received at `first`, the first token the client receives from the position after rescan.
  `count` = tokens received from it: delivered runs in `P`'s entries and in every `MacroArg` entry spelled inside them,
  at any depth (copies a rescan invocation substituted: `RAW(p ID(2),)` counts `p` and `2`). A chain operand: 1;
- `Directive{exp}`: an `IN_DIRECTIVE` stream (`#if F(1)`), `exp` as KM-1's `origin`.
`Empty`: the position put nothing in: an empty argument (no entry, and the raw row is empty or the use is plain, as for
an argument that pre-expands to nothing), an omitted variadic (`VA_ELIDED`), a parameter in a taken `__VA_OPT__` whose
argument is empty. A paste use with a non-empty raw argument but no entry is `Unrecorded`.
`Dropped{exp}` (own variant): an inserted token vanishes. One decision site for the position itself
(`PpRecord::dropped`: an untaken `__VA_OPT__`, the GNU comma removed with an elided `__VA_ARGS__`), and one for
forwarding (`PpRecord::forward`, above).
`Unrecorded` only where data is missing: all under `LOC_SPACE_EXHAUSTED`/`TRUNCATED`; a `REGROUPED` `e`,
`va_taken == None`, a top-level token neither delivered nor consumed (a PCH prefix's).
Also: object-like macros have only chain positions, `Single` expansions none; painted copies are plain tokens.

**Cost.** Full scope only; nothing when the record is off. While recording, `FateLog::runs` becomes `(first, last,
ntoks)`, +4 bytes per delivered run, O(tokens delivered) (re-lexing would need an `Interner` and cannot tell copied
tokens from skipped bytes, `a E b`). KM-1's lazy `FateIndex` gains `by_spelling` (12 bytes per `MacroArg` entry).
Per expansion: O(log n + the position's descendant entries).

**PCH / BMI.** Nothing new is carried, and the PCH format does not change. The inputs are carried tables or KM-1's
`#[snap(skip)]` logs, and the run count lives in the skipped `FateLog`. The prefix's logs are not carried, so a prefix
expansion whose first token was delivered at PCH build is `Unrecorded`. Made rows (`Pasted`/`Stringized`), restored
argument entries (`Empty`) and carried tables (`Forwarded`, `Invoked` by name) still answer.
Never silent: `snap_restore_record` sets `RESTORED` on a carried `Full` record, which was `record complete` before
(a known limit, spec/pp.md). A `FateLog::carry_only` bit, cleared by any other `RESTORED`, keeps KM-1 from appending
`Unrecorded` to the live run's lists for that cause. BMI unchanged: header units replay as source.

**Completeness (`check_fates`).** `FateCheck::carried: CarriedCheck { entries, unrecorded, mismatches: Vec<(DefIx, u32,
ExpIx)>, forward_dangling, forward_cycles }` covers every position of every expanded definition:
- C1: exactly one entry per expansion, in order;
- C2 (from `received`, independent of runs): a received `l` that is a position's first token (the lowest entry's
  base for `P`, or the instance) is exactly that entry's `Delivered{first: l}`, and no other answer has one;
- C3: `count` equals the number of received tokens whose spelling chain passes one of `P`'s entries;
- Forward chains: re-query each `Forwarded{x, a}` through the uses of `a` in `x`'s definition until every answer is
  non-`Forwarded`. `x` or `a` out of range, no use, or no entry for `x` counts as dangling; a revisit counts as a cycle.
Tests assert zero mismatches, unrecorded, dangling and cycles on gap-free units. The `fates` dump adds
`carried <def-key> t<tok> exp <key> <carried>` lines and a `carried-check` line.
