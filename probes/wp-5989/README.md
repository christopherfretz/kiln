# Test programs side by side (WP-5989, draft)

- `test-par.py`: `cargo test` with its test programs side by side, one job token per running program. Usage is in its first lines.
- `test-cmp.py SERIAL.log PARALLEL.log`: compares two logs of one commit by test program, name and result.
- `comparisons.txt`: the three comparisons done so far. Not compared: kiln_sema, kiln_codegen, xtask.

How it was run: `cargo test -p <crate> --no-run`, then, with `RUST_TEST_THREADS=8`,
`<job server client> run -n 4 -- test-par.py -p <crate> --no-fail-fast`.

Known limits:
- Use a FIXED number of slots. It asks for further tokens by polling. Beside clients that wait in a blocking read it gets none, and then runs
  one program at a time. An xtask command should use the job client of WP-5979 instead.
- Read "N at once at most" in the last line: 1 means that nothing ran side by side, and a comparison of such a log proves nothing.
- The longest single test program is the lower bound of the wall time (WP-5988).
