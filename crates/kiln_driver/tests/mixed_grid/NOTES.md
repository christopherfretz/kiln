# Mixed grid (WP-6826): state of the work

Work in progress. Delete this file before the pull request; the doc comment of
`mixed_grid.rs` is the lasting description.

## Done

- `crates/kiln_driver/tests/mixed_grid.rs`: the axis tables, the source
  generator, the runner (all shapes of one kind, when, place and level in one
  pair of sources, split only when it fails), the class of a wrong cell, the
  comparison with the list in both directions, `KILN_MIXED_GRID=full`,
  `KILN_MIXED_GRID=<part of a cell>`, `KILN_MIXED_GRID_BLESS=1`, and the table
  per when and role, written to standard error.
- It compiles and is formatted. The only finished run is the filter
  `k1/s01/w2/ns/O0/`; its five `clang22` cells were seen to be right (the
  output was cut after them).

## Not done

- There is no `known-<arch>.txt`. A full run with `KILN_MIXED_GRID_BLESS=1` was
  started on x86_64 with 4 threads and was stopped, unfinished, after 18
  minutes. The test writes the list and the table only at its end, so nothing is known yet about
  wrong cells, or about a wrong `w0` or `kiln-both` cell.
- The short run was never started, so its time is unknown (the aim: under three
  minutes on eight cores). One cell in eight by the whole cell name reaches
  almost every pair of sources, so it may cost nearly as much as the full run's
  first pass. Choosing by a part of the name that keeps a pair together would
  be cheaper.
- Clippy and the lints were not run. Neither were the two proofs that the test
  can fail (a line removed, a line added for a right cell).
- No changelog fragment: the package allows only these new files.

## Found

- Shape `s18` (a default member initializer binds a reference to a temporary)
  has no defined value with clang 19: it does not extend the temporary in
  aggregate initialization (CWG1815). Probes printed a different number per run
  at `-O0` and 0 at `-O2`. clang 22, g++ 14 and g++ 16.1 print 5. The test
  leaves out the `s18` cells with an object of clang 19, `w0` ones too. A
  listed `w0` cell is not allowed, so this is a choice to confirm.
- kiln with `-fclang-compat=19` printed 5 for `s18` in the same probe, so it
  differs from clang 19 there.
- The partner `g++` is the GCC 16.1 that `KILN_GCC` names, not the `g++` on
  `PATH`: the list depends on the release.
- At file scope the shapes are kept apart by a suffix on every name, because a
  namespace for each would leave nothing at file scope.
- One compile took 0.3 s (`-O0`) to 0.4 s (`-O2`) with a debug `kiln++`, 0.08 s
  with clang 22; a link 0.15 s.

## Next

1. Make a long run show its progress and keep its results (for example a line
   per finished group), then run the full grid and look at `w0` and `kiln-both`
   first.
2. Commit the list, time the short run, and change the choice of cells if it is
   too slow. Run it twice.
3. The two proofs, `cargo fmt --check`, the lints, the pull request with the
   table.
