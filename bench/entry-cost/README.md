# Entry cost

`kiln-entry-cost` measures one parse through the library entry per
recording option (written references, with substitution keys as a
pre-image map pass, the preprocessing record, header lookups, those three
together, and a judging parse that adds keys and declaration extents, also
with an eager or a lazy overlay and in the two-parse pattern), with the CLI driver's PCH and `import std` cache paths as the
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
same tables. `Inputs/` holds tracked inputs whose digests the
harness's tests check, parsed with `--target=x86_64-unknown-linux-gnu`
on any host (`KILN_ENTRY_COST_BLESS=1` rewrites `Inputs/digests.txt`).
