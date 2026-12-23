# WP-5619 addendum: what `end-expr` and the count's operators selected, kept by the statement

RUN = run with a throwaway change on main 15068a2d8 (form (c) plus the held probes), harness build. READ = read from the code only.
**Answer: the preferred shape works, needs no flag, and fits in WP-5619's PR. One condition of the retire operation needs new wording (2b).**

## 1. A range-based `for` today (READ)
- Statement fields, always filled, per instantiation, no flag: `RangeForData { range, begin, end, cond, inc, loop_var, .. }`. begin-expr and end-expr are the
  initializers of `begin` and `end`, `!=` is in `cond`, `++` in `inc`, `*` in `loop_var`'s initializer. The callee is in the expression.
- Written rows at the colon (roles begin, end, `!=`, `++`, `*`, with the ADL sets): only when written references are recorded, which is off by default.
- An expansion statement already reaches begin-expr (`prelude`), and `begin + i` and `*` (each element). It lacks `end-expr`, `begin - begin`, `++`, and
  the count's `!=` or `end - begin`. No written-row role exists for `+` or `-`. "No flag" therefore means a statement field, not rows.

## 2. Shape for the expansion statement
One field beside `prelude` and `expansions`: `count`, a list of expressions, empty unless the statement is iterating and expanded. In order: `end-expr`;
`begin - begin`; `++b`; then `end - begin`, or the first two `!=`; then `begin + N` where the one-pass count made an extra `__iter`.
- RUN, a user iterator found by ADL, three statements (one constant, a constant and a run-time one in a template instantiation): each names its own `end`,
  `-`, `++`, `!=`; `begin`, `+`, `*` come from the existing fields. With another `end` selected and an equal N, the `end` entry changes in all three.
- "As used": a pointer or standard contiguous iterator is counted by `end - begin`, so it shows `-` and no `!=` (READ).
- RUN, identical to main: IR for the 126 `template for` tests (x86_64 and aarch64, -O0 and -O2, levels 22 and 19; 80 and 62 of them give IR); AST, implicit
  AST, written-reference with keys, odr-use, extent and CFG dumps (x86_64, both levels); diagnostics; the 10,000-element stress test (30008 evaluations,
  120019 steps). One of my 24 shapes, a local constexpr tuple, does 2 trial evaluations fewer than main; form (c) alone does the same.
- RUN, corpus, error-free programs, levels 22 and 19: 219 rows on main -> 13, the same as (c) alone. No expansion or thunk row is left; the 13 are the
  `<=>`/`==` source. (The 97 rows outside function bodies stay, as before.) Existing verifiers switched on over the `template for` tests: 0 failures.
  (Level 19 of the corpus and the 24 shapes' evaluation counts ran on the build just before `begin + N` was added; the rest on the final one.)
- **2a. New finding against (c) alone (RUN):** retiring the extra `__iter` leaves its literal N in no statement. On the source of the existing test
  `expansion_counting_leaves_no_orphan_literals` I count 0 orphan literals on main, 1 with (c), 0 with `begin + N` held. I did not run the test itself;
  it should fail with (c) alone. Holding `begin + N` fixes it.
- **2b. Ruling needed (READ):** in the constant form the held `!=` and `end - begin` name the retired `__end` (and `__iter`). The ruling says the retire
  operation accepts only a variable "no statement names". Proposed: "no statement names, except from its counting probes". The variable still loses its
  initializer, so the client's one condition holds; its walk will meet a reference to a variable without one, whose expression is the first entry.
- spec/ast.md 5.1 then says that these probes are held by the statement and are unevaluated. The walks that must learn the field: reachability first; the
  evaluation-key walk, the extents (as unwritten) and a few written-reference walks to check. Codegen, CFG and evaluation read fields by name (READ).

## 3. PCH, image, memory
- **One PCH format step**; the thunk's table (4) shares it. RUN: a restored snapshot gives the same rows as text, and the snapshot check passes.
- **No image format step.** RUN: a module with an expansion statement gets no declaration image and is replayed; the importer shows the same entities.
- Memory (READ): 4 bytes per expansion statement, plus a list of about 5 to 6 ids (20 to 24 bytes) per iterating one. It does not grow with N. The
  expressions themselves are in the arena today, unreachable.

## 4. The thunk
**Something reasonable can:** a side table, function specialization of the reflection intrinsic -> list of five expressions per loop (begin-expr, end-expr,
`!=`, `++`, `*`), filled before the seven variables lose their initializers. The client reaches it from the callee of the intrinsic's call.
- RUN: 5 entries per loop naming the user's functions (built-in `++`/`*` on pointers have no callee), no initialised variable left in the four tests that
  build a thunk, their written-reference and odr-use dumps and x86_64 -O0 IR (level 22) identical to main. Same entries from a restored PCH, which builds no thunk itself, and in an importer.
- Why not hold the body by the function: step 1 showed that this changes other answers.
- Limits: entries exist only where the thunk was built. Both importers I ran built their own; one that takes a carried result and never evaluates would have
  none (READ, not seen). `!=` and `++` name the retired `__begin1`/`__end1`, so 2b's exception must cover this table too.

## 5. Cost
**Under a day of agent work, so by the rule it goes into WP-5619's PR**, as two commits after (c): the statement field, then the thunk's table. The writing
is the small part (well under an hour of mine, with tests); builds and gates on the shared machine set the time, a few hours. The prototype is about
240 added lines. This covers the entities, not ADL sets or routes: written rows for those would be a separate package, if the client wants them.

## Decisions wanted
(1) The field and the table in this PR, yes or no. (2) The wording in 2b. (3) The PCH format number. If (1) is no, 2a still needs `begin + N` held.
