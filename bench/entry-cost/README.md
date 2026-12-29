# Entry cost

`kiln-entry-cost` measures one parse through the library entry per
recording option (written references, with substitution keys as a
pre-image map pass, the preprocessing record, header lookups, those three
together, and a judging parse that adds keys and declaration extents, also
with an eager or a lazy overlay and in the two-parse pattern) and with the
outcome digest of the unit after the parse (`outcome`), with the CLI driver's PCH and `import std` cache paths as the
reference for what the entry does without (WP-5446). The contract is
`spec/bench.md` "Entry cost"; the last recorded table is
[results.md](results.md).

```
cargo build --release -p kiln_driver -p kiln_entry_cost --bin kiln --bin kiln-entry-cost
target/release/kiln-entry-cost run <list> --kiln target/release/kiln --scratch <dir>
```

`<list>` is a local command list (never committed: it names a corpus
outside the repository); `kiln-entry-cost` with no arguments prints its
format. Run it on a quiet host: every measurement is one process, rows
run in rounds (`--runs`, default 3) and the table holds the medians.
`--only <unit,...>` and `--rows <row,...>` narrow a run.

`kiln-entry-cost digest <list> --scratch <dir>` prints, per unit, digests
of the written-reference key table and the declaration-extent table of
the `all` row's parse (WP-5452): equal digests from two builds mean the
same tables. The counts of the unit's outcome digest follow them. `Inputs/` holds tracked inputs whose digests the
harness's tests check, parsed with `--target=x86_64-unknown-linux-gnu`
on any host (`KILN_ENTRY_COST_BLESS=1` rewrites `Inputs/digests.txt`).

## Prefix images (WP-5448)

`prefix-run` measures how much a reusable image of a translation unit's
leading include block could share: the block, its keys over the commands,
the shorter prefixes, the per-header contexts and what an edit or a mass
edit changes (M1-M5), with the work a round still parses under per-header
images (three keys) and under a per-command chain of prefix snapshots.
The design note is `docs/design/prefix-image-entry.md`, and the
last recorded table is [prefix-results.md](prefix-results.md).

```
target/release/kiln-entry-cost prefix-run <list> --scratch <dir> [--counts] \
    [--single <headers>] [--mass <files>]
```

Each unit runs in its own child process (`prefix-one`) and leaves a record
under `<dir>/prefix/`. `prefix-report` rebuilds the tables from the records.
`--counts` skips the wait for a quiet host: the keys and counts hold, but the
timings do not, and the tables say so. `Inputs/prefix/` is the small example
that the unit tests run the key tool on.
