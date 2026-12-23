# WP-5815 step 1: coverage `complete` over a key without an account (`unaccounted=?`)
Base: main 391fc8439, release binary. No product code changed. Programs: pat.cpp, api/ (holes.py, forms.py, silent.py), pat2.sh -> pat2.out.

## (a) Cause: the reading is CONFIRMED, and it is one cause for both symptoms
- `compute_key_account` (written_keys.rs:19767): no region for the key's declaration -> account `?`.
- `selection_coverage_index` (written_refs_selcov.rs:1313) does enter the `?` key in `open_keys`, but under `subst_region_decl(key)`. That walk ends at the declaration that HAS NO REGION
  (the implicit `==`), never at the one that owns the written clause (the `<=>`). `selection_coverage` asks `open_keys.get(p.decl)` with the owner: no hit -> `complete`.
- So a `?` key can by construction never close the point it stands for: the missing region that makes the account `?` also hides whose clause it was.
  The only `?` keys that do block are those whose clause stands in a part refused for another reason (`unsubstituted-part`, `spliced-pattern`, `no-region`), or beside a counted key of the same clause.

## (b) Why `?` and not the count of V and R
- The implicit `==` is made in class/compare/default.rs, not parsed: nobody records a `Constraint` region for it. Rows are recorded (its clause is evaluated), the account is not computed.
- No `unaccounted-silent` line for the same reason: the dump names silent entries of the region only when the account is a number (written_refs_subst.rs:3578).
- `?` CAN become the count: give the `==` the `Constraint` spans of its `<=>` (WP-5686 does exactly this, one call `repeat_constraint_region(f, &[s])`). By reading; not built on main yet.

## Which part of WP-5686's c1cdcbe2d stands alone on main
- `open_repeated_parts` (index): the rule itself stands, but it compares REGIONS of implicit declarations; on main neither the implicit `==` nor an implicit guide has one, so ALONE IT DOES NOTHING.
  With `repeat_constraint_region` (from 6c46c3114, for `==`; 561e27cb4 of WP-5685, for guides) it works. The `==` half needs only that helper + the one call; it needs nothing of the guides' accounts.
- `note_silent_lambda_names`, `region_unaccounted`, `constraint_region_decl -> (decl, accounted)`: need the regions and accounts of lambdas (WP-5645, c9db2b378). Not alone.
- Not covered by c1cdcbe2d: explicit specialization of a member template (WP-5650), abbreviated member template (WP-5645), a `?` key read from an older file.

## (c) Producers of `?` and what coverage says (pat2.sh; clause `(T::v) || (zz(T{}))`, second operand never reached, so a counted key gives 1; levels 22 and 19, C++20 and 23: same answers)
| producer | account | coverage of the clause on main |
|---|---|---|
| implicit `==`: member, friend, class nested in a template | `?` | **complete** (friend with the clause's second name: uncovered) |
| implicit guide: of a constructor, class head, alias template, inherited constructor | `?` | the constructor's own key (counted) blocks when it is checked too; **complete** when that key has count 0 or the guide is tried and not chosen |
| abbreviated member template | `?` | **complete** for the first operand (`part=Members`), second `unsubstituted-part` |
| abbreviated function template | `?` | incomplete (`unsubstituted-part`) |
| lambda in a function template: generic, non-generic, its conversion function | `?` | **complete** (`part=Body`) |
| lambda in a variable template's initializer | `?` | **complete** (`part=VarInit`) |
| lambda in an alias template, in a default template argument | `?` | incomplete (`spliced-pattern`) |
| generic lambda outside a template | `?` | **complete** (no part) |
| explicit specialization of a member template | `?` | **complete** on the PRIMARY's clause; the specialization's own: `no-region` |
| written `==`, `<=>`, guide, member, member template, friend, destructor, conversion function, partial specialization, variable template, inherited constructor | count | incomplete (key-account): right |
Only `sat` keys had `?` here and on the units below. A template template parameter's clause has NO key at all and is `complete` (`part=TtpParams`): not a `?`, noted only.

Other readers of the account treat `?` as open: certificate (`subst_reliance`: own verdict only for `Some(0)`), delegation to a `?` key (`is_delegation_linked` false -> the caller is charged), default-argument charge, any-order closure.
Per-place lines: no silent line is printed for a `?` key (the reader sees `?` only). The census counts it as `no-account`. So only the selection coverage (and what reads it) is wrong.

## (d) Other implicit declarations with a copied clause
Implicit guides (all four forms above): same hole. Inherited constructors: no; the key is the base constructor's own, counted. Lambda conversion function: same hole.

## Requal API (RUN on main's source: api/probe_5815.rs, log probe1.log, levels 22 and 19)
Program (site `f`; the opening of `legacy` is split at CUT, either half moves to `modern`; asked for both edits):
```cpp
#include <compare>
namespace legacy {
struct Y { static constexpr bool v = true; }; struct N { static constexpr bool v = false; };
constexpr bool f(Y) { return true; } constexpr bool f(N) { return true; }
// CUT
template <class T> struct U { int v; T t() const; std::strong_ordering operator<=>(const U &) const requires (T::v) || (f(T{})) = default; };
}
using legacy::U;
auto r1 = U<legacy::Y>{1} == U<legacy::Y>{1}; auto r2 = U<legacy::N>{1} == U<legacy::N>{1};
```
| function | implicit `==` (this program) | the same clause on a written `==` |
|---|---|---|
| `dependent_site_admissible` | **`Ok`** (2 lost definitions, 0 lost ADL, `RecordedRows`) | `NoEvidence(Coverage(KeyAccount))` |
| `dependent_site_respell_admissible` | passes the coverage gate, then `InvalidSpelling(DependentName)` | `NoEvidence(Coverage(KeyAccount))` |
Same with the clauses `requires { f(this->t()); }` and `([](auto x) { return f(x); }(T{}))`. An abbreviated member template with the lambda clause: `Ok` too; the same with a written template head refuses.
So the first function DOES admit a site over an open account. The second is stopped by a later, unrelated rule for this clause (its spelling is in a mangled signature), not by the account.

Is such an `Ok` false in its result? Looked for, NOT found: api/holes.py, 14 producers x 26 clause forms x 2 argument sets, 658 programs without an error, level 22, C++20: 10 points are `complete` with rows=0, and in all 10
removing the declaration changes nothing (the operand is never reached). No lookup that was really made lacked a row. So: an admission without evidence, no program with a wrong consequence.

`verify_selection_twins` (selection_verify.rs:80, by reading): `Complete` only chooses which recorded runs are replayed at unvisited twins. A `?` key's run is replayed like any other and must first reproduce its own rows, else it is skipped.
A wrong `complete` costs an extra check, never a wrong statement; after the fix those runs are no longer replayed.

## Size of the hole: both all-headers units (main's release binary; `plain` = headers alone, `use` = with explicit instantiations and a main)
"Depends on a `?` key" is decided from the dump text (count.py): a `complete` point has a row of a `?` key, or stands in the clause of the declaration a `?` key names. The second rule does not see a class head's clause for a guide
without a row; checked by hand for the guides below. The count is of points, not of keys.
```
libc++ C++17 level 19 plain | ? keys 0 (guides 0 other 0) | complete 31099 | depend on ?: 0 
libc++ C++17 level 19 use | ? keys 0 (guides 0 other 0) | complete 31078 | depend on ?: 0 
libc++ C++17 level 22 plain | ? keys 0 (guides 0 other 0) | complete 30410 | depend on ?: 0 
libc++ C++17 level 22 use | ? keys 0 (guides 0 other 0) | complete 30392 | depend on ?: 0 
libc++ C++20 level 19 plain | ? keys 0 (guides 0 other 0) | complete 37344 | depend on ?: 0 
libc++ C++20 level 19 use | ? keys 30 (guides 3 other 27) | complete 37286 | depend on ?: 0 
libc++ C++20 level 22 plain | ? keys 0 (guides 0 other 0) | complete 36669 | depend on ?: 0 
libc++ C++20 level 22 use | ? keys 30 (guides 3 other 27) | complete 36600 | depend on ?: 0 
libc++ C++23 level 19 plain | ? keys 7 (guides 1 other 6) | complete 39887 | depend on ?: 0 
libc++ C++23 level 19 use | ? keys 32 (guides 3 other 29) | complete 39813 | depend on ?: 0 
libc++ C++23 level 22 plain | ? keys 7 (guides 1 other 6) | complete 41494 | depend on ?: 0 
libc++ C++23 level 22 use | ? keys 32 (guides 3 other 29) | complete 41395 | depend on ?: 0 
libstdc++ C++17 level 19 plain | ? keys 0 (guides 0 other 0) | complete 29295 | depend on ?: 0 
libstdc++ C++17 level 19 use | ? keys 0 (guides 0 other 0) | complete 29269 | depend on ?: 0  (self-check: 3 errors)
libstdc++ C++17 level 22 plain | ? keys 0 (guides 0 other 0) | complete 29296 | depend on ?: 0 
libstdc++ C++17 level 22 use | ? keys 0 (guides 0 other 0) | complete 29276 | depend on ?: 0  (self-check: 3 errors)
libstdc++ C++20 level 19 plain | ? keys 2 (guides 0 other 2) | complete 37357 | depend on ?: 0 
libstdc++ C++20 level 19 use | ? keys 2 (guides 0 other 2) | complete 37316 | depend on ?: 0  (self-check: 3 errors)
libstdc++ C++20 level 22 plain | ? keys 2 (guides 0 other 2) | complete 37359 | depend on ?: 0 
libstdc++ C++20 level 22 use | ? keys 2 (guides 0 other 2) | complete 37322 | depend on ?: 0  (self-check: 3 errors)
libstdc++ C++23 level 19 plain | ? keys 6 (guides 4 other 2) | complete 40281 | depend on ?: 1 
libstdc++ C++23 level 19 use | ? keys 6 (guides 4 other 2) | complete 40240 | depend on ?: 1  (self-check: 3 errors)
libstdc++ C++23 level 22 plain | ? keys 6 (guides 4 other 2) | complete 40289 | depend on ?: 1 
libstdc++ C++23 level 22 use | ? keys 6 (guides 4 other 2) | complete 40252 | depend on ?: 1  (self-check: 3 errors)
```
**1 point, pattern "implicit guide of a constructor": libstdc++ C++23, `tuple:968:55` (`requires (is_default_constructible_v<_Elements> && ...)`, key of the guide with an empty pack, 1 row). 0 at C++17 and C++20, 0 in libc++.**
`?` keys stand at 41 positions over both levels: 9 of guides, 32 of abbreviated function templates or constructors (`subrange`, `<format>`). Their clauses are already refused for another reason, or hold no dependent selection.
Corpus: running (corpus-22.log, corpus-19.log).

## Found beside it (main, not this package)
`#include <unordered_map>` + `template class std::unordered_map<int, int>;` with `-fkiln-written-ref-keys -fkiln-dump-written-refs -fsyntax-only`: "kiln internal check failed (written-reference ranges): misheaded link" twice and
"key ... PLACE_INCOMPLETE (unplaced)" (libstdc++ 14, C++17 and C++23, levels 22 and 19; no error without the keys).
