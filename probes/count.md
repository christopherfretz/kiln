# WP-5787: the count of plain variables over the 456 units

Files to copy together: `units/count.py`, `units/count.patch`, `units/units.jsonl` (all beside this file).
The patch only makes the compiler print. Neutrality was checked on 181587034: a tool on the unpatched library lists the same 71,664 facts over the 51 units (per unit, by the two words and the last part of the name). `units/count.patch.sha` names the sha the patch was made from; it also applies to the merge 02d0e7682.

1. **Build** (in a scratch tree at the gated sha; never commit it): `git apply count.patch && cargo build --release -p kiln_driver --bin kiln`, then a link named `kiln++` to `target/release/kiln`. The patch adds output to stderr.
2. **Run:** `python3 -I count.py <that kiln++> <LLVM source root> <compile_commands.json> units.jsonl out.jsonl 6 > count.txt`. Each unit runs with its own flags from the database (less `-c`, `-o` and the dependency options) plus `-w -fsyntax-only -fkiln-static-init-facts -fclang-compat=<clang_level of the unit, 19>`. The database must be configured with GENERATED headers present (tablegen `.inc` files): here 70 units stopped only for those.
3. **Read:** `count.txt`: `units:` says how many ran (`ok`), failed (`rc N`) or are not in the database; `units where every listed variable is plain: X of <ok>` is the answer; `listed variables not found by name` must be 0, or X is too low. The rest is all variables by kind and by first node off the list; names are in `out.jsonl.names.txt`.

How it reads the output: the patched compiler prints one line `PLAIN <tab> kind <tab> static-init word <tab> static-plain word <tab> chain <tab> name` per variable with a fact. `kind` is `inst` (static member or variable template), `ilocal` (static local of an instantiation) or `ord`. A listed variable is matched by its qualified name without spaces; with several of the same name, one that is not plain wins.
Without the patch the same words stand in `kiln++ <flags> -fdump-ast` as `static-init=` and `static-plain=`, but that dump leaves out declarations of included headers, so it cannot replace the count.

## Count on 181587034 (the first one, on e903ccf6b, had the same output)
456 units: 335 not in the database here, 70 stop at a missing generated `.inc`, 51 ran. Listed variables: 269 of 271 plain; units with every listed variable plain: 49 of 51; not found by name: 0.
