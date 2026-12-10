# WP-5043: macro records through a PCH prefix and a BMI import (design note)

**Today.** A recording PCH carries all of `PpRecord` but `fates: FateLog` (`#[snap(skip)]`): delivered runs `(first,
last, ntoks)`, puncts `(loc, exp)`, `__VA_OPT__` outcomes `(exp, taken)`, directive lines `(#, eol)`, `last_hi`. So a
carried `Full` record is `RESTORED` and, through the prefix, KM-1 `fates`/`fates_of_copy` and KM-4 `carried` end in
`Unrecorded` (so will KM-3's `delivered_before`: it reads the runs); KM-2 `written_range` is `Unknown` on a prefix file or
argument span (`written_file`'s `is_snapshot_prefix_loc` guard). Exact already: KM-5 `body_tokens`, `Place::Body`.

**References; no remap.** Runs, puncts, dirs hold `Loc`s (file and macro); puncts and va_opt an `ExpIx`. The rest is
derived (lazy `FateIndex`) from carried rows (`DefIx`, `ExpIx`, args, `MacroDef.body` token indices) and the source
manager's `MacroArg` entries. The snapshot restores the source manager whole (same `Loc`s, `FileId`s; the consumer
allocates after them), the interner (same `Symbol`s) and the record's rows at the same indices, sharing the macro table's
`Arc`s. The map is the identity: decoding only validates.

**Change (PCH).** (1) `FateLog` derives `Snap`: the logs and `last_hi` go inside the record (bulk rows of 12/8/5/8 bytes);
`index` stays skipped (first query builds it); `carry_only` goes. Eager: ~21% of the record, ~1 ms to decode.
(2) `check`: every `exp` < `exps.len()`, dirs `#` <= eol file locations, a run's ends in one range or entry; a bad log
refuses the snapshot (replay), never a panic. (3) `RecordCarry::Restored` sets no `RESTORED`: complete, dump equal to the
`-include` compile's (WP-2113's contract, undoing WP-5024's change). (4) `written_file` refuses a prefix span only under
`RESTORED`. (5) `check_fates`: a delivery in a carried run (`runs[..n]`, `n` noted at restore) is received at PCH build;
one with no written place (`spelled_in` Outside) is unchecked, as such a token is. Record off: nothing written. FORMAT 302.

**Stays `RESTORED`, named** (`PpRecord::restored_why() -> RestoredWhy` bits; dump `record incomplete: restored (<names>)`):
`not-carried` (PCH built without recording), `structure-prefix` (`Structure` PCH, `Full` consumer), `state-record`
(`install_state`: no rows), `unseen-definition`. Unchanged: `SHADOW_INCOMPLETE`; `NotAFile` (virtual/overlay prefix text).

**BMI: nothing new** (`IMAGE_VERSION` unchanged). The importer never preprocesses a named module's purview (WP-2113,
spec/modules.md §11.11): no expansion to answer; it keeps an `ImageUnit`, sets `IMPORTED`, and a client joins the
interface compile's record by `file:offset` keys. Nor can the image carry it: its location space is partial (ranges and
entries a carried declaration names). Header units and replayed capsules record as source: already complete.

**Cost, `<bits/stdc++.h>`** (bench/pch `gnu`, `-std=c++26`, release, medians of 7, probe build). PCH without record
38,677,292 B before and after; with `-fkiln-pp-record` 47,520,169 -> 49,928,535 B (+5.07%; record 8.84 -> 11.25 MB);
rows: runs 60,374, puncts 30,665, va_opt 0, dirs 179,818 (60% of the added bytes). `PpRecord` decode 9.19 -> 9.29 ms
(empty unit), 7.68 -> 9.13 ms (`gnu.cpp`), in the 175-260 ms restore noise; restored `bytes()` 9.62 -> 12.75 MB (live
17.58 MB); peak RSS 106.0 -> 108.4 MB (+2.2%). bench/pch does not record: 0% on its rows.

**Tests (phase 2).** `-include h.hpp` vs `-include-pch h.pch`: every KM query equal by `file:offset` key, `check_fates`
clean, dumps equal (`record complete`): nested expansions, argument copies, `#`/`##`, `__VA_OPT__`, `#undef`/redefinition,
push/pop_macro, the prefix's last run; each `RESTORED` reason; a damaged log refuses; module replay vs image.
