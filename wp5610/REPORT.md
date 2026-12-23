# WP-5610 step 1: a defaulted secondary comparison whose `==`/`<=>` ordinary lookup finds is deleted

Compilers: clang++ 22.1.8, clang++ 19.1.7, g++ 14.2.0 (Debian), all x86_64. `main` = kiln++ of 15068a2d8. Builds used:

- **f1** = main + my throwaway change (one file, `overload/oper.rs`; diff in section a).
- **t3** = main + WP-5557's trial change (its throwaway 3, NOT its final form).
- **f2** = main + WP-5557's trial change + my change.

"22"/"19" after a build = `-fclang-compat=22` / `=19`.

## Short answer

- Cause: after adding an operator candidate, the code writes its "rewritten" mark on the LAST candidate in the list. The defaulted
  function itself is excluded and never added, so when its turn comes the mark is written on the candidate before it: the good
  `==`/`<=>` is relabelled "not rewritten", and the function is deleted. Confirmed by f1.
- The defect is wider than the brief: member primaries under a defaulted `friend`, primaries in the class's own namespace, and even
  defaulted PRIMARY comparisons (`==`, `<=>`), depending on declaration order.
- With f1 no program that both clangs and g++ reject is accepted. Two newly accepted groups need a ruling: one that g++ accepts and both clangs
  reject (c1, ruling 1), and one that both clangs accept with a warning but the standard makes deleted or ill-formed (c2 and c3, ruling 2).
- WP-4943 (as described in one line; its own program not seen) is the same cause.

## (a) Cause

Line numbers are of main 15068a2d8, under `crates/kiln_sema/src/`.

1. `overload/oper.rs:477` sets `set.exclude` to the defaulted function. `overload/best.rs:100-103` (`add_candidate_body_at`) returns
   without pushing a candidate when it meets that function.
2. `overload/oper.rs:998-1002` (`add_nonmember_oper`) and `:1097-1100` (`add_member_opers`) then still do
   `set.cands.last_mut()` and set `rewrite` (`Rewrite::None` for the operator's own name). The write lands on the previous candidate.
3. `overload/best.rs:362` prefers the candidate now marked `None` over its own reversed twin, and `class/compare/analyze.rs:355`
   (`:555` when the winner is deleted) deletes the function: "this non-rewritten comparison function would be the best match".

So it needs the `==`/`<=>` to be in the list BEFORE the defaulted function is visited. The order is: ordinary-lookup non-members (own
name, then rewritten name), members (same), ADL functions. That explains every row below: an in-class `!=` (visited as a member) is hurt by any
`==` ordinary lookup finds; a friend `!=` (visited last, by ADL) is hurt by a member or an earlier-declared `==`; a hidden friend `==` is never
hurt by this. At level 22 function templates are deferred, so a template `==` is not in the list yet; at level 19 it is (row c06 of WP-5557).

Confirmed by the throwaway change below, which remembers the index before the add and writes only if something was added there:

```diff
diff --git a/crates/kiln_sema/src/overload/oper.rs b/crates/kiln_sema/src/overload/oper.rs
index f9a9ab79b..be878d87f 100644
--- a/crates/kiln_sema/src/overload/oper.rs
+++ b/crates/kiln_sema/src/overload/oper.rs
@@ -957,6 +957,7 @@ impl Sema<'_, '_> {
             return;
         }
         let reversed_too = ops.len() == 2 && self.should_add_reversed(d, ops[1]);
+        let n = set.cands.len();
         if self.kind_of(d) == DeclKind::FunctionTemplate {
             if rewrite == Rewrite::None {
                 // [over.match.oper]/3.2 with [temp.deduct.call]: the
@@ -971,7 +972,7 @@ impl Sema<'_, '_> {
                     IcsOptions::NONE,
                     loc,
                 );
-                if let Some(c) = set.cands.last_mut() {
+                if let Some(c) = set.cands.get_mut(n) {
                     c.adl_only = adl_only;
                 }
             } else {
@@ -996,7 +997,7 @@ impl Sema<'_, '_> {
         let (t1, t2) = (types[0], types.get(1).copied());
         if self.acceptable_nonmember(d, t1, t2) {
             self.add_candidate(set, d, found, CandidateKind::Function, IcsOptions::NONE);
-            if let Some(c) = set.cands.last_mut() {
+            if let Some(c) = set.cands.get_mut(n) {
                 c.rewrite = rewrite;
                 c.adl_only = adl_only;
             }
@@ -1010,8 +1011,9 @@ impl Sema<'_, '_> {
             } else {
                 Rewrite::DifferentReversed
             };
+            let n = set.cands.len();
             self.add_reversed(set, d, found, CandidateKind::Function, rw);
-            if let Some(c) = set.cands.last_mut() {
+            if let Some(c) = set.cands.get_mut(n) {
                 c.adl_only = adl_only;
             }
         }
@@ -1094,8 +1096,9 @@ impl Sema<'_, '_> {
             if reversed {
                 self.add_reversed(set, d, f, CandidateKind::Method, rewrite);
             } else {
+                let n = set.cands.len();
                 self.add_candidate(set, d, f, CandidateKind::Method, IcsOptions::NONE);
-                if let Some(x) = set.cands.last_mut() {
+                if let Some(x) = set.cands.get_mut(n) {
                     x.rewrite = rewrite;
                 }
             }
@@ -1142,6 +1145,7 @@ impl Sema<'_, '_> {
         let (Some(o), Some(&a)) = (set.object, set.args.first()) else { return };
         set.object = Some(a);
         set.args[0] = o;
+        let n = set.cands.len();
         if self.kind_of(d) == DeclKind::FunctionTemplate {
             self.add_template_candidate(set, d, found, None, kind, IcsOptions::NONE, set.loc);
         } else {
@@ -1149,7 +1153,9 @@ impl Sema<'_, '_> {
         }
         set.object = Some(o);
         set.args[0] = a;
-        let n = set.cands.len() - 1;
+        if set.cands.len() == n {
+            return;
+        }
         let r = set.cands[n].ics.clone();
         if r.len() == 1 {
             set.ics.push(Ics::Ellipsis);
```

`add_reversed` (`oper.rs:1152`, `cands.len() - 1`) has the same shape. The same write-to-last pattern is at `oper.rs:974`, `:1014`,
`overload/call.rs:652`, `:865`, `:949`, `range_for.rs:1075`, `templ/deduce_call.rs:4006`. For those I have only read the code; no probe
shows a wrong result (five x86 `target`-multiversion programs, the other way a candidate is skipped, are right on main).

**Primary comparisons are hit too.** Predicted from the code, then shown. Rejected by main at both levels, C++20 and C++23; exit 7 with
clang 22, clang 19, g++, f1, f2. With the two marked declarations swapped main accepts it. The `<=>` form (`p02_ss_out_order1`) behaves the same.

```cpp
// p01_eq_out_order1
struct M { int v; };
struct L;
bool operator==(const M&, M);
bool operator==(const L&, const L&);
struct L { M m; friend bool operator==(const L&, const L&); };
bool operator==(const L&, const L&) = default;
bool operator==(const M& a, M b) { return a.v == b.v; }
int main() { L a{{1}}, b{{1}}; return a == b ? 7 : 50; }
// swapping lines 3 and 4 (the two operator== declarations) makes main accept
```

**It also changes which code is compiled, silently.** `x/req.cpp`: exit 7 with both clangs, g++ and f1; exit 50 with main (only a warning):

```cpp
struct L { int v; constexpr bool operator==(const L& o) const { return v == o.v; }
  friend constexpr bool operator!=(const L&, const L&) = default; };
template <class T> constexpr int pick() { if constexpr (requires(const T& a) { a != a; }) return 7; else return 50; }
int main() { return pick<L>(); }
```

## (b) Probe table

### b1. Which operator is selected (295 programs = 59 shapes x `!= < <= > >=`)

A cell is the operator that ran, read from the exit code: 1 member, 2 non-member in the class's namespace, 3 found by ordinary lookup only,
4 hidden friend, 5 template, 6 `(const L&, L)`, 7 through a using-declaration, 8 through a using-directive, 9 the base's operator (local class).
REJ = does not compile. The exit code also holds whether the operands were swapped and the result; no row had them wrong or swapped.
Row name: `in` = defaulted in the class, `out` = member defaulted outside, `friend` = friend defaulted in the class, `nonmem` = friend defaulted
outside; `ct_` class template, `lc_` local class, `lct_` local class of a template. Flags: `-std=c++20`, no others.
**The whole C++23 table is byte-identical** (generated and compared for all 11 columns).

```
row                      cl22    cl19     gcc  main22  main19   t3_22   t3_19   f1_22   f1_19   f2_22   f2_19  ops
in_member                   1       1       1       1       1       1       1       1       1       1       1  all 5
in_ns                       2       2       2     REJ     REJ     REJ     REJ       2       2       2       2  all 5
in_ord                      3       3       3     REJ     REJ     REJ     REJ       3       3       3       3  all 5
in_hidden                   4       4       4       4       4       4       4       4       4       4       4  all 5
in_tmpl                     5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
in_tmplord                  5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
in_rev                      6       6       6     REJ     REJ     REJ     REJ       6       6       6       6  all 5
in_using                    7       7       7     REJ     REJ     REJ     REJ       7       7       7       7  all 5
in_udir                     8       8       8     REJ     REJ     REJ     REJ       8       8       8       8  all 5
out_member                  1       1       1       1       1       1       1       1       1       1       1  all 5
out_ns                      2       2       2     REJ     REJ     REJ     REJ       2       2       2       2  all 5
out_ord                   REJ     REJ       3     REJ     REJ     REJ     REJ       3       3       3       3  all 5
out_hidden                  4       4       4       4       4       4       4       4       4       4       4  all 5
out_tmpl                    5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
out_tmplord               REJ     REJ       5       5     REJ       5     REJ       5       5       5       5  all 5
out_rev                     6       6       6     REJ     REJ     REJ     REJ       6       6       6       6  all 5
out_using                 REJ     REJ       7     REJ     REJ     REJ     REJ       7       7       7       7  all 5
out_udir                  REJ     REJ       8     REJ     REJ     REJ     REJ       8       8       8       8  all 5
friend_member               1       1       1     REJ     REJ     REJ     REJ       1       1       1       1  all 5
friend_ns                   2       2       2     REJ     REJ     REJ     REJ       2       2       2       2  all 5
friend_ord                  3       3       3     REJ     REJ     REJ     REJ       3       3       3       3  all 5
friend_hidden               4       4       4       4       4       4       4       4       4       4       4  all 5
friend_tmpl                 5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
friend_tmplord              5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
friend_rev                  6       6       6     REJ     REJ     REJ     REJ       6       6       6       6  all 5
friend_using                7       7       7     REJ     REJ     REJ     REJ       7       7       7       7  all 5
friend_udir                 8       8       8     REJ     REJ     REJ     REJ       8       8       8       8  all 5
nonmem_member               1       1       1       1       1       1       1       1       1       1       1  all 5
nonmem_ns                   2       2       2       2       2       2       2       2       2       2       2  all 5
nonmem_ord                REJ     REJ       3       3       3       3       3       3       3       3       3  all 5
nonmem_hidden               4       4       4       4       4       4       4       4       4       4       4  all 5
nonmem_tmpl                 5       5       5       5       5       5       5       5       5       5       5  all 5
nonmem_tmplord            REJ     REJ       5       5       5       5       5       5       5       5       5  all 5
nonmem_rev                  6       6       6       6       6       6       6       6       6       6       6  all 5
nonmem_using              REJ     REJ       7       7       7       7       7       7       7       7       7  all 5
nonmem_udir               REJ     REJ       8       8       8       8       8       8       8       8       8  all 5
ct_in_member                1       1       1       1       1       1       1       1       1       1       1  all 5
ct_in_hidden                4       4       4       4       4       4       4       4       4       4       4  all 5
ct_in_nstmpl                2       2       2       2     REJ       2     REJ       2       2       2       2  all 5
ct_in_ordtmpl               3       3       3     REJ     REJ       3     REJ     REJ     REJ       3       3  all 5
ct_in_nsnontmpl             2       2       2     REJ     REJ     REJ     REJ       2       2       2       2  all 5
ct_in_ordnontmpl            3       3       3     REJ     REJ     REJ     REJ     REJ     REJ       3       3  all 5
ct_out_member               1       1       1       1       1       1       1       1       1       1       1  all 5
ct_out_hidden               4       4       4       4       4       4       4       4       4       4       4  all 5
ct_out_nstmpl               2       2       2       2     REJ       2     REJ       2       2       2       2  all 5
ct_out_ordtmpl            REJ     REJ       3       3     REJ       3     REJ       3       3       3       3  all 5
ct_out_nsnontmpl            2       2       2     REJ     REJ     REJ     REJ       2       2       2       2  all 5
ct_out_ordnontmpl         REJ     REJ       3     REJ     REJ     REJ     REJ       3       3       3       3  all 5
ct_friend_member            1       1       1     REJ     REJ     REJ     REJ       1       1       1       1  all 5
ct_friend_hidden            4       4       4       4       4       4       4       4       4       4       4  all 5
ct_friend_nstmpl            2       2       2       2     REJ       2     REJ       2       2       2       2  all 5
ct_friend_ordtmpl           3       3       3     REJ     REJ       3     REJ     REJ     REJ       3       3  all 5
ct_friend_nsnontmpl         2       2       2     REJ     REJ     REJ     REJ       2       2       2       2  all 5
ct_friend_ordnontmpl        3       3       3     REJ     REJ     REJ     REJ     REJ     REJ       3       3  all 5
lc_member                   1       1       1       1       1       1       1       1       1       1       1  all 5
lc_tmpl                     5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
lc_tmplord                  5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
lc_base                     9       9       9     REJ     REJ     REJ     REJ       9       9       9       9  all 5
lct_tmpl                    5       5       5       5     REJ       5     REJ       5       5       5       5  all 5
```

Reading it:
- f1 gives clang's answer wherever clang accepts, except `ct_*_ordtmpl` and `ct_*_ordnontmpl` with `in`/`friend` (20 programs). Those need
  WP-5557's change AND mine: f2 is right at both levels; t3 alone has `ordtmpl` at level 22 only and never `ordnontmpl`.
- No row is wrong on main and fully right with t3 alone, so none here belongs to WP-5557 only. `ct_*_ordtmpl` at level 22 does (t3_22 right).
- `out_*`/`nonmem_*` rows with REJ under both clangs: section c1.

### b2. Must stay deleted or ill-formed (compiled with `-c`, forms `!=`, `<`, `>=`)

ok = accepted, okw = accepted with a warning, REJ = rejected. "text": f1's diagnostics equal clang's (line, column, wording) at both levels
and both standards. C++23 is the same except where noted (order there: the nine columns).

```
row                               cl22   cl19    gcc main22 main19  f1_22  f1_19  f2_22  f2_19  text  ops
d01_none_in                        REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d01_none_friend                    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS ne lt ge
d01_none_out                       REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d01_none_nonmem                    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d02_samename_nonmember             REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d02_samename_only                  REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d02_samename_after_primary         REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d03_ambig_member_nonmember         REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d03_ambig_member_friend            REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS ne lt ge
d04_ambig_two_ns                   REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d05_private_base                   REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d05_protected_base                  ok     ok     ok     ok     ok     ok     ok     ok     ok  same    ne lt ge
d05_private_base_nonmember_too     okw    okw    REJ    REJ    REJ    okw    okw    okw    okw  same    ne lt ge
d06_deleted_nonmember              REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d06_deleted_hidden                 REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS ne lt ge
d06_deleted_member                 REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS ne lt ge
d07_int_nonmember                  okw    okw     ok    REJ    REJ    okw    okw    okw    okw  same    ne
d07_int_nonmember                   ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    lt ge
d07_int_member                     okw    okw     ok    REJ    REJ    okw    okw    okw    okw  same    ne
d07_int_member                      ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    lt ge
d07_struct_nonmember               REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne
d07_struct_nonmember               REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS lt ge
d07_booltype_nonmember             REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne
d07_booltype_nonmember             okw    okw     ok    REJ    REJ     ok     ok     ok     ok  DIFFERS lt ge
d07_void_nonmember                 REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne
d07_void_nonmember                 REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS lt ge
d09_wrong_return                   REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d10_conversion_only                REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d10_conversion_and_nonmember        ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    ne lt ge
d11_constexpr_from_nonconstexpr    REJ    REJ    okw    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge   [C++23: ok ok ok REJ REJ ok ok ok ok]
d12_nonconst_params_only           REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d13_declared_after                 REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d14_heterogeneous_ambig            okw    okw    REJ    REJ    REJ    okw    okw    okw    okw  same    ne lt ge
d15_constraint_fails               REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d16_worse_samename_base             ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    ne lt ge
d17_better_samename                REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d18_hidden_by_inner_ns             REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d19_unused                          ok     ok     ok    okw    okw     ok     ok     ok     ok  same    ne lt ge
d19_unused_friend_member            ok     ok     ok    okw    okw     ok     ok     ok     ok  same    ne lt ge
d19_unused_none                    okw    okw     ok    okw    okw    okw    okw    okw    okw  same    ne lt ge
d20_byvalue_nonconst_member         ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    ne lt ge
d21_noexcept                        ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    ne lt ge
d22_constexpr                      REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d23_ct_none                        REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d23_ct_ambig                        ok     ok     ok    REJ    REJ     ok     ok     ok     ok  same    ne lt ge
d23_ct_deleted                     REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  DIFFERS ne lt ge
d23_ct_samename                    REJ    REJ     ok    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d24_local_none                     REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
d24_local_ambig                    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ    REJ  same    ne lt ge
w01_friend_ne_member_eq             ok     ok     ok    okw    okw     ok     ok     ok     ok  same    -
w02_friend_ne_fwd_eq                ok     ok     ok    okw    okw     ok     ok     ok     ok  same    -
w03_friend_ne_defaulted_member_eq    ok     ok     ok    okw    okw     ok     ok     ok     ok  same    -
w04_friend_ne_hidden_eq             ok     ok     ok     ok     ok     ok     ok     ok     ok  same    -
w05_friend_lt_member_ss             ok     ok     ok    okw    okw     ok     ok     ok     ok  same    -
w06_friend_ne_implicit_eq           ok     ok     ok    okw    okw     ok     ok     ok     ok  same    -
```

- **f1 and f2 accept exactly what clang accepts here**, row by row, level by level, C++20 and C++23. The programs newly
  accepted against main that the standard, as I read it, does not allow are d14 and d05_private_base_nonmember_too (ambiguous; g++ deletes them) and d07 int with
  `!=` (g++ accepts): clang accepts all three with a warning, and f1 gives the same warning. See c2, c3.
- Programs and clang's exact diagnostics: appendix.
- Text: main differs from clang in 89 of 138 programs, f1 and f2 in 21; every one of the 21 also differs on main. They are:
  (i) 15 uses of a deleted defaulted FRIEND. clang: "overload resolution selected deleted operator '!='" + "candidate function has been implicitly
  deleted"; kiln: "object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted". Not this defect: a defaulted
  friend `==` with a reference member does it too (`x/fr.cpp`). Ruling 4.
  (ii) 6 `<`/`>=` rows of d07 where `<=>` returns a struct, void or bool: a missing "while rewriting comparison ..." note or a missing
  `-Wtautological-constant-compare`. kiln lacks both for a plain `a < b` as well (`x/plain.cpp`).

### b3. Other checks with f1 (and f2 where said)

- PCH, module (BMI kind 1 and 2) and module image: six shapes run right in text and all four carriers with f1 and f2 (main rejects all six).
- Conformance dirs of main's tree with f1: class.compare, class.compare.default, class.compare.secondary, class.eq, class.spaceship, expr.spaceship,
  over.match.oper, over.match.best, over.match.funcs, over.built, over.oper, stmt.ranged at levels 22 and 19 (class.compare: 22 only);
  written_refs at 22 (683 tests). 0 failed.
- WP-5557's xfail test for this package (`class.compare.secondary/template-ordinary-lookup-nonmember-eq-19.cpp`) compiles with f2 at both levels.

## (c) Standard against clang

No copy of the standard is on this host and fetching it was refused, so **the wording here is from memory and must be checked against
the text before it goes into a test or the spec.** [class.compare.secondary]/2: the operator function is defined as deleted if overload
resolution, as applied to `x @ y`, does not result in a usable candidate, or the selected candidate is not a rewritten candidate; the defaulted function
itself is not a candidate in that overload resolution. [class.compare.default]/1: name lookups and access checks in the implicit definition are done from
a context equivalent to its function body.

By that text the rejected rows of b1 are valid: the `==` is a rewritten candidate for `x != y`, however it was found.

1. **Member or friend defaulted OUTSIDE the class, operator found by ordinary lookup only** (`out_ord`, `out_using`, `out_udir`,
   `out_tmplord`, the same `nonmem_*` rows, `ct_out_ord*`). Standard as I read it, and g++: valid. Both clangs do only ADL for this form and
   reject:
   ```
   7:9: error: defaulting this equality comparison operator would delete it after its first declaration
   7:9: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
   ```
   (relational: "... no viable three-way comparison function for 'L'"; class template: "invalid operands to binary expression ('const n::L<int>' and
   'const L<int>')"). main already accepts all `nonmem_*` rows, and the template rows at 22. f1 newly accepts the `out_*` ones. WP-5557 has the same
   difference for class templates and records it in deviations.md; that row covers class templates only.
2. **An operator that is ambiguous with its own reversed form** (d14, d05_private_base_nonmember_too). Ambiguous by the standard, g++ deletes;
   both clangs accept with "ISO C++20 considers use of overloaded operator '!=' ... to be ambiguous despite there being a unique best viable
   function". kiln already follows clang for a written `a != b`; f1 gives clang's answer and text here too, where main rejects.
3. **`==` returning int** (d07 int). [over.match.oper]: a rewritten `==` must return `bool`. clang and f1 accept `!=` with
   "ISO C++20 requires return type of selected 'operator==' function for rewritten '!=' comparison to be 'bool', not 'int'"; g++ accepts silently.
4. g++ alone accepts d02 and d17 (a same-name operator is the best match), d23_samename, d10_conversion_only and d13 (declared after). The
   standard deletes the first three; both clangs and kiln reject all five.

## (d) WP-4943

Same cause. I know the draft only by its one-line description. This program gives the spurious warning on main at both levels, C++20 and C++23
("explicitly defaulted equality comparison operator is implicitly deleted"), and nothing with clang 22, clang 19, g++, f1 or f2:

```cpp
// w01_friend_ne_member_eq
struct L { int v; bool operator==(const L& o) const { return v == o.v; }
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```

Likewise w02 (`==` declared before the class), w03 (defaulted member `==`), w05 (friend `<` with member `<=>`), w06 (friend `!=`, implicit `==`).
w04 (hidden friend `==`) has no warning anywhere, as the cause predicts. The operator is also really deleted, so it is more than a warning.

## (e) Operator selected, against clang's IR

`ir.py`: `-std=c++20 -w --target=<t> -nostdinc++ -isystem inc -O0 -S -emit-llvm`, the ordered callee names of every function, 295 programs of b1.

| build | against | x86_64-unknown-linux-gnu | aarch64-unknown-linux-gnu |
|---|---|---|---|
| f1 22 | clang 22 | 225 same, 0 different, 70 rejected by either | 225 / 0 / 70 |
| f1 19 | clang 19 | 225 / 0 / 70 | 225 / 0 / 70 |
| f2 22 | clang 22 | 245 / 0 / 50 | 245 / 0 / 50 |
| f2 19 | clang 19 | 245 / 0 / 50 | 245 / 0 / 50 |

The 50 are the programs of c1, which clang rejects: no clang IR exists, and the only second opinion is g++'s exit code, which agrees. The other 20 of the 70
are the `ct_` rows that need WP-5557. Exit codes (b1) agree with clang's for every program clang accepts.

## The fix for step 2

- Write through what the add really added: let `add_candidate`/`add_template_candidate` say whether they pushed, and use that at every
  place listed in (a), not only the two proven ones. The proven part is in `overload/oper.rs` alone.
- **None of WP-5557's files is touched. Still base step 2 on WP-5557's final head**: 20 rows need both changes, its xfail test must
  be turned on by this fix, and both edit spec/ast.md 18.16.4 and the same deviations row.
- Tests to add: the proven shapes at 22 and 19, the primary-order pair, the requires-expression program, the w rows with no warning expected, and the b2 rows.

### spec/ast.md 18.16.4

Wrong now: "in a valid program it is found by argument-dependent lookup alone (with clang, a candidate ordinary lookup finds there is the best match
without rewriting, which deletes the function, [class.compare.secondary]/2), so its routes are `adl-*`." clang does no such thing. Proposed:

> A secondary comparison's rewritten `<=>` or `==` takes the same path. It may be a member, or a non-member found by ordinary lookup, by
> argument-dependent lookup, or by both; its routes are those of a subobject row (`Ordinary` routes and `udir` from the capture, `adl-*` from the
> live lookup; a member has none). The defaulted function itself is not a candidate. The function is deleted when the selected
> operator is not a rewritten candidate, i.e. has the defaulted operator's own name ([class.compare.secondary]/2).

The written-reference dump of f1 already shows this: `ne_in_ord` `how=unqualified routes=ord(::->operator==@4:6)`; `ne_in_ns` `how=both` with `ord(...)` and
`adl-ns(...)`; `ne_friend_member` `how=member routes=none`; all `rewritten`. The sentences after it on specializations are WP-5557's.

## Rulings needed

1. c1, non-template form: accept (standard, g++) and widen WP-5557's deviations row to non-template classes, as my table assumes? Following clang instead means
   a rule for `out` forms, and rejecting `nonmem_*` rows main accepts today.
2. c2 and c3: "the standard decides" would keep these deleted; f1 accepts them with clang's warning, as kiln already does for a written `a != b`. I recommend
   clang's answer, so that a defaulted `!=` and a written one agree.
3. Scope: take the primary-comparison rows and all write-to-last places into this package? I recommend yes, it is one fix.
4. The use-site text of a deleted defaulted friend (b2 i): separate package? I recommend yes.
5. Close WP-4943 into this package, after checking its own program against the fix?
6. Base step 2 on WP-5557's final head?

## Not run, not proved

- The standard's wording (from memory). WP-4943's own program.
- Kiln's own suites (crate tests, xtask lints, keys sweep, written_refs_carry, format_record). Conformance ran on f1 only, not f2; WP-5557's new tests not run beyond the one named.
- aarch64 beyond the IR comparison, macOS, g++ 16, libc++ 19 headers: not on this host.
- f2 uses WP-5557's trial change; its branch has moved on. The 20 `ct_` rows must be run again on its final head.
- The other write-to-last places: read only.

## Files

In the probe directory of the run (not on this branch, except the report, the diff and the programs in the appendices): `t/` programs (from `gen.py`, `gend.py`), `run.sh` (runs a list), `tabgen.py`/`rep.py` (tables), `diag.py` (text), `ir.py`, `car/run.sh` (PCH, modules),
`x/` single programs, `out/` raw results, `throwaway1.diff`, `bin/f1`, `bin/f2`. The worktree holds only uncommitted throwaway changes.

## Appendix 1: programs of b1 (the `!=` form)

`<`, `<=`, `>`, `>=` are the same with `std::strong_ordering operator<=>`.

```cpp
// ne_in_member
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L { int v; bool operator==(const L& y) const { who = 1; first = this; const L& x = *this; return x.v == y.v; }
  bool operator!=(const L&) const = default; };
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_ns
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L; bool operator==(const L& x, const L& y);
struct L { int v; bool operator!=(const L&) const = default; };
bool operator==(const L& x, const L& y) { who = 2; first = &x; return x.v == y.v; }
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_ord
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { struct L; }
bool operator==(const n::L& x, const n::L& y);
namespace n {
struct L { int v; bool operator!=(const L&) const = default; };
}
bool operator==(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v == y.v; }
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_hidden
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L { int v; friend bool operator==(const L& x, const L& y) { who = 4; first = &x; return x.v == y.v; }
  bool operator!=(const L&) const = default; };
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_tmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
template <class T> bool operator==(const T& x, const T& y) { who = 5; first = &x; return x.v == y.v; }
struct L { int v; bool operator!=(const L&) const = default; };
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_tmplord
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
template <class T> bool operator==(const T& x, const T& y) { who = 5; first = &x; return x.v == y.v; }
namespace n {
struct L { int v; bool operator!=(const L&) const = default; };
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_rev
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L; bool operator==(const L& x, L y);
struct L { int v; bool operator!=(const L&) const = default; };
bool operator==(const L& x, L y) { who = 6; first = &x; return x.v == y.v; }
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_using
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { struct L; }
namespace m { bool operator==(const n::L& x, const n::L& y); }
using m::operator==;
namespace n {
struct L { int v; bool operator!=(const L&) const = default; };
}
namespace m { bool operator==(const n::L& x, const n::L& y) { who = 7; first = &x; return x.v == y.v; } }
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_in_udir
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { struct L; }
namespace m { bool operator==(const n::L& x, const n::L& y); }
using namespace m;
namespace n {
struct L { int v; bool operator!=(const L&) const = default; };
}
namespace m { bool operator==(const n::L& x, const n::L& y) { who = 8; first = &x; return x.v == y.v; } }
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_out_ns
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L; bool operator==(const L& x, const L& y);
struct L { int v; bool operator!=(const L&) const; };
bool L::operator!=(const L&) const = default;
bool operator==(const L& x, const L& y) { who = 2; first = &x; return x.v == y.v; }
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_out_ord
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { struct L; }
bool operator==(const n::L& x, const n::L& y);
namespace n {
struct L { int v; bool operator!=(const L&) const; };
bool L::operator!=(const L&) const = default;
}
bool operator==(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v == y.v; }
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_friend_member
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L { int v; bool operator==(const L& y) const { who = 1; first = this; const L& x = *this; return x.v == y.v; }
  friend bool operator!=(const L&, const L&) = default; };
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_friend_ns
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
struct L; bool operator==(const L& x, const L& y);
struct L { int v; friend bool operator!=(const L&, const L&) = default; };
bool operator==(const L& x, const L& y) { who = 2; first = &x; return x.v == y.v; }
}
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ne_nonmem_ord
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { struct L; }
bool operator==(const n::L& x, const n::L& y);
namespace n {
struct L { int v; friend bool operator!=(const L&, const L&); };
bool operator!=(const L&, const L&) = default;
}
bool operator==(const n::L& x, const n::L& y) { who = 3; first = &x; return x.v == y.v; }
int main() { n::L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ct_ne_in_nstmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { template <class T> struct L; }
namespace n {
template <class T> bool operator==(const L<T>& x, const L<T>& y);
template <class T> struct L { T v; bool operator!=(const L&) const = default; };
template <class T> bool operator==(const L<T>& x, const L<T>& y) { who = 2; first = &x; return x.v == y.v; }
}
int main() { n::L<int> a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ct_ne_in_ordtmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { template <class T> struct L; }
template <class T> bool operator==(const n::L<T>& x, const n::L<T>& y);
namespace n {
template <class T> struct L { T v; bool operator!=(const L&) const = default; };
}
template <class T> bool operator==(const n::L<T>& x, const n::L<T>& y) { who = 3; first = &x; return x.v == y.v; }
int main() { n::L<int> a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ct_ne_in_nsnontmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { template <class T> struct L; }
namespace n {
bool operator==(const L<int>& x, const L<int>& y);
template <class T> struct L { T v; bool operator!=(const L&) const = default; };
bool operator==(const L<int>& x, const L<int>& y) { who = 2; first = &x; return x.v == y.v; }
}
int main() { n::L<int> a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ct_ne_in_ordnontmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { template <class T> struct L; }
bool operator==(const n::L<int>& x, const n::L<int>& y);
namespace n {
template <class T> struct L { T v; bool operator!=(const L&) const = default; };
}
bool operator==(const n::L<int>& x, const n::L<int>& y) { who = 3; first = &x; return x.v == y.v; }
int main() { n::L<int> a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ct_ne_out_ordnontmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n { template <class T> struct L; }
bool operator==(const n::L<int>& x, const n::L<int>& y);
namespace n {
template <class T> struct L { T v; bool operator!=(const L&) const; };
template <class T> bool L<T>::operator!=(const L&) const = default;
}
bool operator==(const n::L<int>& x, const n::L<int>& y) { who = 3; first = &x; return x.v == y.v; }
int main() { n::L<int> a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// ct_ne_friend_member
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
namespace n {
template <class T> struct L { T v; bool operator==(const L& y) const { who = 1; first = this; const L& x = *this; return x.v == y.v; }
  friend bool operator!=(const L&, const L&) = default; };
}
int main() { n::L<int> a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
// lc_ne_tmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
template <class T> bool operator==(const T& x, const T& y) { who = 5; first = &x; return x.v == y.v; }
int f() { struct L { int v; bool operator!=(const L&) const = default; }; L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
int main() { return f(); }
// lc_ne_base
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
struct B { int v; };
bool operator==(const B& x, const B& y) { who = 9; first = &x; return x.v == y.v; }
int f() { struct L : B { bool operator!=(const L&) const = default; }; L a{{1}}, b{{2}}; bool r = a != b; return who * 4 + r; }
int main() { return f(); }
// lct_ne_tmpl
#include <compare>
int who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result
template <class T> bool operator==(const T& x, const T& y) { who = 5; first = &x; return x.v == y.v; }
template <class T> int f() { struct L { T v; bool operator!=(const L&) const = default; }; L a{1}, b{2}; bool r = a != b; return who * 4 + (first == &b ? 2 : 0) + r; }
int main() { return f<int>(); }
```

The remaining shapes combine these; all are in `t/`.

## Appendix 2: programs of b2 and clang 22's diagnostics

Each block: the `!=` form of the row (or its only form), then clang 22 at C++20 (`-c`), error/warning/note lines only.

**d01_ne_none_in**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:53: note: replace 'default' with 'delete'
3:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
2:24: note: explicitly defaulted function was implicitly deleted here
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d01_ne_none_friend**
```
#include <compare>
struct L { int v; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:31: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:31: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:64: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:31: note: candidate function has been implicitly deleted
```

**d01_ne_none_out**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const; };
bool L::operator!=(const L&) const = default;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:9: error: defaulting this equality comparison operator would delete it after its first declaration
3:9: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d01_ne_none_nonmem**
```
#include <compare>
struct L { int v; friend bool operator!=(const L&, const L&); };
bool operator!=(const L&, const L&) = default;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:6: error: defaulting this equality comparison operator would delete it after its first declaration
3:6: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d02_ne_samename_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&); bool operator!=(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:53: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:53: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:24: note: explicitly defaulted function was implicitly deleted here
2:53: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d02_ne_samename_only**
```
#include <compare>
struct L; bool operator!=(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:53: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:24: note: explicitly defaulted function was implicitly deleted here
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d02_ne_samename_after_primary**
```
#include <compare>
struct L; bool operator!=(const L&, const L&); bool operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:53: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:24: note: explicitly defaulted function was implicitly deleted here
2:16: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d03_ne_ambig_member_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; bool operator==(const L&) const; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:57: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:57: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:16: note: candidate function
3:24: note: candidate function
3:86: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:57: note: explicitly defaulted function was implicitly deleted here
3:57: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:16: note: candidate function
3:24: note: candidate function
```

**d03_ne_ambig_member_friend**
```
#include <compare>
struct L { int v; bool operator==(const L&) const; friend bool operator==(const L&, const L&); friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:108: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:108: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:24: note: candidate function
2:64: note: candidate function
2:141: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:24: note: candidate function
2:24: note: candidate function (with reversed parameter order)
2:64: note: candidate function
2:108: note: candidate function has been implicitly deleted
```

**d04_ne_ambig_two_ns**
```
#include <compare>
namespace n { struct L; }
namespace m { struct B { int v; }; bool operator==(const n::L&, const n::L&); }
namespace n { bool operator==(const L&, const L&);
struct L : m::B { bool operator!=(const L&) const = default; }; }
using n::L;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
5:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
5:24: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
3:41: note: candidate function
4:20: note: candidate function
5:53: note: replace 'default' with 'delete'
7:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
5:24: note: explicitly defaulted function was implicitly deleted here
5:24: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
3:41: note: candidate function
4:20: note: candidate function
```

**d05_ne_private_base**
```
#include <compare>
struct B { int v; private: bool operator==(const B&) const; };
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:21: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:21: note: defaulted 'operator!=' is implicitly deleted because it would invoke a private 'operator==' member of 'B'
2:33: note: declared private here
3:50: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:21: note: explicitly defaulted function was implicitly deleted here
3:21: note: defaulted 'operator!=' is implicitly deleted because it would invoke a private 'operator==' member of 'B'
2:33: note: declared private here
```

**d05_ne_protected_base**
```
#include <compare>
struct B { int v; protected: bool operator==(const B&) const; };
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d05_ne_private_base_nonmember_too**
```
#include <compare>
struct L; struct B { int v; private: bool operator==(const B&) const; };
bool operator==(const B&, const L&);
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
4:56: warning: ISO C++20 considers use of overloaded operator '!=' (with operand types 'const L' and 'const L') to be ambiguous despite there being a unique best viable function [-Wambiguous-reversed-operator]
5:45: note: in defaulted equality comparison operator for 'L' first required here
3:6: note: ambiguity is between a regular call to this operator and a call with the argument order reversed
```

**d06_ne_deleted_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&) = delete;
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:24: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:16: note: 'operator==' has been explicitly marked deleted here
3:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:24: note: explicitly defaulted function was implicitly deleted here
3:24: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:16: note: 'operator==' has been explicitly marked deleted here
```

**d06_ne_deleted_hidden**
```
#include <compare>
struct L { int v; friend bool operator==(const L&, const L&) = delete; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:84: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:84: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:31: note: 'operator==' has been explicitly marked deleted here
2:117: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:31: note: candidate function has been explicitly deleted
2:84: note: candidate function has been implicitly deleted
```

**d06_ne_deleted_member**
```
#include <compare>
struct L { int v; bool operator==(const L&) const = delete; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:73: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:73: note: defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function
2:24: note: 'operator==' has been explicitly marked deleted here
2:106: note: replace 'default' with 'delete'
3:45: error: overload resolution selected deleted operator '!='
2:24: note: candidate function has been explicitly deleted
2:24: note: candidate function (with reversed parameter order) has been explicitly deleted
2:73: note: candidate function has been implicitly deleted
```

**d07_ne_int_nonmember**
```
#include <compare>
struct L; int operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: warning: ISO C++20 requires return type of selected 'operator==' function for rewritten '!=' comparison to be 'bool', not 'int' [-Wrewrite-not-bool]
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:15: note: declared here
```

**d07_ne_int_member**
```
#include <compare>
struct L { int v; int operator==(const L&) const; friend bool operator!=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:102: warning: ISO C++20 requires return type of selected 'operator==' function for rewritten '!=' comparison to be 'bool', not 'int' [-Wrewrite-not-bool]
3:45: note: in defaulted equality comparison operator for 'L' first required here
2:23: note: declared here
```

**d07_ne_struct_nonmember**
```
#include <compare>
struct L; struct X {}; X operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: error: return type 'X' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:26: note: declared here
```

**d07_ne_booltype_nonmember**
```
#include <compare>
struct L; struct X { operator bool() const; }; X operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: error: return type 'X' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:50: note: declared here
```

**d07_ne_void_nonmember**
```
#include <compare>
struct L; void operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: error: return type 'void' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:16: note: declared here
```

**d09_ne_wrong_return**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; int operator!=(const L&) const = default; };
int main() {}
```
```
3:23: error: return type for defaulted equality comparison operator must be 'bool', not 'int'
```

**d10_ne_conversion_only**
```
#include <compare>
struct L { int v; operator int() const; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:46: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:19: note: defaulted 'operator!=' is implicitly deleted because a builtin comparison function using this conversion would be the best match for the comparison
2:75: note: replace 'default' with 'delete'
3:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
2:46: note: explicitly defaulted function was implicitly deleted here
2:19: note: defaulted 'operator!=' is implicitly deleted because a builtin comparison function using this conversion would be the best match for the comparison
```

**d10_ne_conversion_and_nonmember**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; operator int() const; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d11_ne_constexpr_from_nonconstexpr**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; constexpr bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:19: error: defaulted definition of equality comparison operator cannot be declared constexpr because it invokes a non-constexpr comparison function
2:16: note: non-constexpr comparison function declared here
```

**d12_ne_nonconst_params_only**
```
#include <compare>
struct L; bool operator==(L&, L&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:16: note: candidate function not viable: 1st argument ('const L') would lose const qualifier
3:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:24: note: explicitly defaulted function was implicitly deleted here
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:16: note: candidate function not viable: 1st argument ('const L') would lose const qualifier
```

**d13_ne_declared_after**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const = default; };
bool operator==(const L&, const L&);
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
2:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
2:24: note: explicitly defaulted function was implicitly deleted here
```

**d14_ne_heterogeneous_ambig**
```
#include <compare>
struct L; struct A { A(const L&); }; bool operator==(const L&, A);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:59: warning: ISO C++20 considers use of overloaded operator '!=' (with operand types 'const L' and 'const L') to be ambiguous despite there being a unique best viable function [-Wambiguous-reversed-operator]
4:45: note: in defaulted equality comparison operator for 'L' first required here
2:43: note: ambiguity is between a regular call to this operator and a call with the argument order reversed
```

**d15_ne_constraint_fails**
```
#include <compare>
struct L; template <class T> requires (sizeof(T) > 1000) bool operator==(const T&, const T&);
struct L { int v; bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:63: note: candidate template ignored: constraints not satisfied [with T = L]
2:40: note: because 'sizeof(L) > 1000' (4 > 1000) evaluated to false
3:53: note: replace 'default' with 'delete'
4:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
3:24: note: explicitly defaulted function was implicitly deleted here
3:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:63: note: candidate template ignored: constraints not satisfied [with T = L]
2:40: note: because 'sizeof(L) > 1000' (4 > 1000) evaluated to false
```

**d16_ne_worse_samename_base**
```
#include <compare>
struct B { int v; }; struct L; bool operator!=(const B&, const B&); bool operator==(const L&, const L&);
struct L : B { bool operator!=(const L&) const = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d17_ne_better_samename**
```
#include <compare>
struct B { int v; }; struct L; bool operator!=(const L&, const L&); bool operator==(const B&, const B&);
struct L : B { bool operator!=(const L&) const = default; };
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
3:21: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:37: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
3:50: note: replace 'default' with 'delete'
4:43: error: attempt to use a deleted function
3:21: note: explicitly defaulted function was implicitly deleted here
2:37: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d18_ne_hidden_by_inner_ns**
```
#include <compare>
namespace n { struct L; }
bool operator==(const n::L&, const n::L&);
namespace n { struct Q {}; bool operator==(Q, Q);
struct L { int v; bool operator!=(const L&) const = default; }; }
using n::L;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
5:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
5:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
4:33: note: candidate function not viable: no known conversion from 'const L' to 'Q' for 1st argument
5:53: note: replace 'default' with 'delete'
7:45: error: object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted
5:24: note: explicitly defaulted function was implicitly deleted here
5:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
4:33: note: candidate function not viable: no known conversion from 'const L' to 'Q' for 1st argument
```

**d19_ne_unused**
```
#include <compare>
struct L; bool operator==(const L&, const L&);
struct L { int v; bool operator!=(const L&) const = default; };
int main() {}
```
```
(accepted, no diagnostic)
```

**d19_ne_unused_friend_member**
```
#include <compare>
struct L { int v; bool operator==(const L&) const; friend bool operator!=(const L&, const L&) = default; };
int main() {}
```
```
(accepted, no diagnostic)
```

**d19_ne_unused_none**
```
#include <compare>
struct L { int v; bool operator!=(const L&) const = default; };
int main() {}
```
```
2:24: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:24: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:53: note: replace 'default' with 'delete'
```

**d20_ne_byvalue_nonconst_member**
```
#include <compare>
struct L { int v; bool operator==(L&); friend bool operator!=(L, L) = default; };
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d21_ne_noexcept**
```
#include <compare>
struct L; bool operator==(const L&, const L&) noexcept; struct K; bool operator==(const K&, const K&);
struct L { int v; bool operator!=(const L&) const = default; };
struct K { int v; bool operator!=(const K&) const = default; };
extern L l; extern K k;
static_assert(noexcept(l != l)); static_assert(!noexcept(k != k));
int main() {}
```
```
(accepted, no diagnostic)
```

**d22_ne_constexpr**
```
#include <compare>
struct L; constexpr bool operator==(const L&, const L&); struct K; bool operator==(const K&, const K&);
struct L { int v; bool operator!=(const L&) const = default; };
constexpr bool operator==(const L&, const L&) { return true; }
struct K { int v; bool operator!=(const K&) const = default; };
constexpr L l{1}; constexpr K q{1};
static_assert((l != l) == false);
constexpr bool z = q != q;
int main() {}
```
```
8:16: error: constexpr variable 'z' must be initialized by a constant expression
8:22: note: non-constexpr function 'operator!=' cannot be used in a constant expression
5:24: note: declared here
```

**d23_ne_ct_none**
```
#include <compare>
template <class T> struct S { T v; bool operator!=(const S&) const = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:45: error: object of type 'const L' (aka 'const S<int>') cannot be compared because its 'operator!=' is implicitly deleted
2:41: note: explicitly defaulted function was implicitly deleted here
2:41: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'S<int>'
```

**d23_ne_ct_ambig**
```
#include <compare>
template <class T> struct S; template <class T> bool operator==(const S<T>&, const S<T>&);
template <class T> struct S { T v; bool operator==(const S&) const; friend bool operator!=(const S&, const S&) = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
(accepted, no diagnostic)
```

**d23_ne_ct_deleted**
```
#include <compare>
template <class T> struct S { T v; bool operator==(const S&) const = delete; friend bool operator!=(const S&, const S&) = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
int main() {}
```
```
3:45: error: overload resolution selected deleted operator '!='
2:41: note: candidate function has been explicitly deleted
2:41: note: candidate function (with reversed parameter order) has been explicitly deleted
2:90: note: candidate function has been implicitly deleted
```

**d23_ne_ct_samename**
```
#include <compare>
template <class T> struct S; bool operator!=(const S<int>&, const S<int>&); bool operator==(const S<int>&, const S<int>&);
template <class T> struct S { T v; bool operator!=(const S&) const = default; }; using L = S<int>;
bool g(const L& a, const L& b) { return a.operator!=(b); }
int main() {}
```
```
4:43: error: attempt to use a deleted function
3:41: note: explicitly defaulted function was implicitly deleted here
2:35: note: defaulted 'operator!=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison
```

**d24_ne_local_none**
```
#include <compare>
int main() { struct L { int v; bool operator!=(const L&) const = default; }; L a{1}; return a != a; }
```
```
2:37: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
2:37: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
2:66: note: replace 'default' with 'delete'
2:95: error: object of type 'L' cannot be compared because its 'operator!=' is implicitly deleted
2:37: note: explicitly defaulted function was implicitly deleted here
2:37: note: defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'
```

**d24_ne_local_ambig**
```
#include <compare>
struct B { int v; }; struct C2 { int w; }; bool operator==(const B&, const B&); bool operator==(const C2&, const C2&);
int main() { struct L : B, C2 { bool operator!=(const L&) const = default; }; L a{{1},{2}}; return a != a; }
```
```
3:38: warning: explicitly defaulted equality comparison operator is implicitly deleted [-Wdefaulted-function-deleted]
3:38: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:49: note: candidate function
2:86: note: candidate function
3:67: note: replace 'default' with 'delete'
3:102: error: object of type 'L' cannot be compared because its 'operator!=' is implicitly deleted
3:38: note: explicitly defaulted function was implicitly deleted here
3:38: note: defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous
2:49: note: candidate function
2:86: note: candidate function
```

**w01_friend_ne_member_eq**
```
struct L { int v; bool operator==(const L& o) const { return v == o.v; }
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w02_friend_ne_fwd_eq**
```
struct L; bool operator==(const L&, const L&);
struct L { int v; friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w03_friend_ne_defaulted_member_eq**
```
struct L { int v; bool operator==(const L&) const = default;
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w04_friend_ne_hidden_eq**
```
struct L { int v; friend bool operator==(const L&, const L&) = default;
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w05_friend_lt_member_ss**
```
#include <compare>
struct L { int v; auto operator<=>(const L&) const = default;
  friend bool operator<(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```

**w06_friend_ne_implicit_eq**
```
#include <compare>
struct L { int v; auto operator<=>(const L&) const = default;
  friend bool operator!=(const L&, const L&) = default; };
int main() { return 0; }
```
```
(accepted, no diagnostic)
```
