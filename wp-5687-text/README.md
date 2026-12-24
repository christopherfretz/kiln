# WP-5687: PR text and compare programs

- `pr-body.md`: the draft of the PR text (first line = title). Written on 839b81fcd, before the merge of WP-5584's final head.
- `trivcmp.rs`: put it into `crates/kiln_driver/examples/` (do not commit it there), `cargo build --release -p kiln_driver --example trivcmp`.
  One command line: the call's answer against the option's, and how many rows are trivially constructed objects.
- `trivcmp.py BIN LIST OUT [flags]`: the same over a list of units.
- `compare.py BASE HEAD LIST OUT [flags]`: two kiln++ over a list: IR, AST dump with the facts, diagnostics, exit code, and the order check.
- LIST has one unit per line: name, tab, its command line. Level 19: add `-fclang-compat=19` as a flag.
- Memory limit 8 GiB per run; 4 at a time (`compare.py`: environment variable `W`).
