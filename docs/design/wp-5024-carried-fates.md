# WP-5024 (KM-4) `PpRecord::carried`: design note

**API** (new `crates/kiln_pp/src/record/carried.rs`, `record_methods!`): `carried(sm, def: DefIx, tok: u32) -> impl
ExactSizeIterator<Item = (ExpIx, Carried)>`, `carried_positions(def) -> Vec<u32>`. Positions are body indices (as in
`body_tokens`): a parameter use (`param_uses`: plain, `#x`'s `x`, paste operand, inside `__VA_OPT__`) or a plain token
that is a `##` chain's first operand (`a` of `a ## b ## c`, `b`/`c` only if parameters; `,` of `, ## __VA_ARGS__`).
Another `tok`, or a definition never expanded: empty. Else exactly one entry per `exps_of(def)`, in expansion order:
what became of the first token the position put into `e`'s result (what an insertion in front of it would precede).

**Nothing stored per expansion; derived.** The first token is:
- For a parameter use, it is the copy at the lowest base among the source manager's `MacroArg` entries whose expansion
  point is `P = e.entry + def.rel[tok].lo`. `relocate` makes these entries for every substitution, recording or not.
  KM-1's `copies` index already has them sorted by `P`. Raw copies (paste operands) and pre-expanded copies (plain
  uses) each have their own `P`, so a parameter used twice, or both pasted and plain, gives independent positions.
- For a chain's plain first operand, it is the instance `e.entry + def.rel[tok].lo` in `e`'s `Body` entry.
That token is walked by KM-1's `Walk` in `ctx_of(e)`, with a new `cut` flag that stops the walk at its first event:
- `Forwarded{x, a}`: the token was collected as argument `a` of invocation `x` in the same stream (`G(x)` in a body,
  `f(f(1))`, or an invocation opened before `e`). The same holds when `e` ran inside the pre-expansion of argument `a`
  of `h` and the token reached the end of that stream: `Forwarded{h, a}`. The caller then calls `carried` on that
  parameter's uses in `x`'s or `h`'s definition (F2, one level at a time). If `x` is `REGROUPED`: `Unrecorded`.
- `Pasted{made}`: an operand of a made token (`ops`: `x ## y` with one-token `x`, a chain's `a`); `Stringized{made}`:
  `#x` (`strs[(e, tok)]`, `""` too) or a copy in `#__VA_OPT__( )` (`ops`). A many-token `x ## y` starts with a copied,
  unjoined token, walked on (F3). The made token's own fates: `fates_of_made(made)`.
- `Invoked{exp}`: the token is the name or `(`, `,`, `)` of an invocation in the same stream (`names`, `puncts`), e.g.
  `x(1)` with `x` = `F`, or `F LP(...)` with `LP` giving `(`. It is also `Invoked` as a builtin's operand. A copy that
  is `_Pragma`'s string operand is `Directive{exp: the _Pragma}`.
- `Delivered{first, count}`: the token is in a top-level delivered run. `first` is the received location. `count` is
  the number of the position's own tokens the client received: the token counts of the delivered runs inside `P`'s
  entries (a run never crosses an entry). A chain operand gives 1.
- `Directive{exp}`: an `IN_DIRECTIVE` stream (`#if F(1)`, `#include M(x)`). `exp` is KM-1's `origin` (`e` for a copy).
`Empty`: the position put nothing into the result. That is an empty argument (`P` has no entry and either the raw
argument row is empty or the use is plain, e.g. an argument `E` that expands to nothing), an elided variadic
(`VA_ELIDED`, no argument row), an untaken `__VA_OPT__` (`va_taken == Some(false)`), or the GNU comma removed with an
elided `__VA_ARGS__`. A paste use whose raw argument is non-empty but has no entry is `Unrecorded`, not `Empty`.
`Unrecorded` appears only where data is missing: every entry under `LOC_SPACE_EXHAUSTED` (copies not relocated) or
`TRUNCATED`; else a `REGROUPED` `e`, `va_taken == None`, depth > 512, or a top-level token neither delivered nor
consumed (KM-1's rule; restored PCH prefix, below).
Other cases: object-like macros have only chain positions; a trivial `Single` expansion has none (`is_trivial`
refuses a parameter, and the body has no `##`); painted or recursive copies (`#define f(x) f(x)`) are plain tokens; a
directive inside the arguments is not an argument (its line is in `dirs`; expansions on it are `IN_DIRECTIVE`);
each redefinition is its own `DefIx`.

**Cost.** Full scope only; nothing when the record is off. The one change while recording: `FateLog::runs` becomes
`(first, last, ntoks)`, +4 bytes per delivered run, O(tokens delivered); re-lexing would need an `Interner` and cannot
tell copied tokens from skipped bytes (`a E b`). The query reuses KM-1's lazy `FateIndex` (no new vectors): O(log n +
runs in `P`'s entries) per expansion. Phase 2 measures `bytes()`/RSS on and off (all-headers unit, macro-heavy TU).

**PCH / BMI.** Nothing new is carried. The inputs are carried tables (exps, args, made rows, definitions, the source
manager's expansion entries) or KM-1's `#[snap(skip)]` logs. The run count lives inside the skipped `FateLog`, so
`pch-snapshot-format.txt` stays unchanged (phase 2 checks). A carried prefix was not delivered in the consuming run, so
its walks end in `Unrecorded`, except where made rows give `Pasted`/`Stringized` or restored entries give `Empty`.
No record restored: no rows. BMI unchanged: header units replay as source; the importer never preprocesses images.

**Completeness (`check_fates`).** `FateCheck` gets `carried`, `carried_unrecorded` and `carried_mismatches:
Vec<(DefIx, u32, ExpIx)>`, checked for every position of every expanded definition. C1: exactly one entry per
`exps_of(def)`, in order. C2 (closed world, independent of runs): every received `l` that is a position's first token
(the base of `P`'s first `MacroArg` entry, or a chain operand's `Body` instance) is exactly one `Delivered{first: l}`,
and every `Delivered` is such an `l`. C3: `count` equals the number of received tokens whose immediate entry is one of
`P`'s. Positions with an `Unrecorded` are counted, not checked (tests assert zero on gap-free units). The `fates` dump
gets `carried <def-key> t<tok> exp <key> <carried>` lines and a `carried-check` line.
