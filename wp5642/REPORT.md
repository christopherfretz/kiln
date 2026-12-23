# WP-5642 step 1: `QualifierUnstable` under the remove / add gate

Main is 301d44dbb. "Before" is eef2d5562, an ancestor of main that lacks WP-5578 (PR #1917).
Each statement is marked **run** (from output) or **reading** (from source). QU = `QualifierUnstable`, NNM = `NotNamespaceMember`.
"Gated row" = a row with a lookup route through a namespace-scope or translation-unit-scope using-declaration of a scoped or class-scope enumerator. "Entries" = `remove` / `add` entries.

## Answers

- **(a)** Before WP-5578 a gated row got QU in four ways: two routes, the closed qualified call, an own `using` row that names a type and an enumerator, and a session whose edited view has an inline-namespace collision. A fifth way, for a removed namespace-scope unscoped enumerator, is not the gate. A split group cannot occur with entries.
- **(b)** Rule A: under the gate, combine the routes as before WP-5578, and let the result leave through one exit that passes QU and turns everything else into NNM. No Ok can leave.
- **(c)** Leave `NoEvidence` rows at NNM. Keeping their reason is just as safe and as small, but it changes a landed pin and breaks the "NNM -> QU only" condition.
- **(d)** None. In two random sets (736,893 rows in sessions with entries) rule A never answered QU where the old code answered NNM, Ok or `NoEvidence`.

## (a) How the old code reached QU

All programs start with `namespace ext { enum class E { a = 4 }; int f(); }`. The answers are **run**, and the same at compat 19 and 22. "remove f" is an unrelated entry.

**1. Two routes through using-declarations in two namespaces that both move** (F19).
```
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
namespace u { using namespace p; using namespace q; }
int use() { return int(u::a); }
int unq() { using namespace p; using namespace q; return int(a); }
```
rename p -> y, q -> z, plus any entry: before QU, main NNM, for `u::a` and for the unqualified `a`.
- Same answers for each entry tried: remove either using-directive, one or both using-declarations, `ext::E`, or `f`; add `f`; add a using-declaration; remove and add it.
- Same with p and q re-homed instead of renamed, with an enclosing namespace renamed or re-homed, with two inline namespaces, with `using enum`, with class-scope enumerators, and at `-std=c++17`.
- Chained rows: with `namespace r { using p::a; } namespace s { using p::a; }`, `u` nominating r and s, and r, s renamed, both `u::a` and the own row `using u::a;` do this.

**2. The closed-qualified-call arm.** p, q, u as above:
```
template <class T> int g(T t) { return u::a(t); }
```
rename p -> y, q -> z, remove f: before QU, main NNM.

**3. An own using-declaration row that names a type and an enumerator.**
```
namespace p { struct a {}; using ext::E::a; }
namespace q { using p::a; }        // this row
```
rename p -> y, remove f: before QU, main NNM. Two causes (**reading**):
- The routes agree, but the declared `Using` has one shadow with an owner (the struct) and one without (the enumerator), which is a split.
- If the struct is moved (remove from p, add to a new namespace), its route already disagrees with the enumerator's.

If the struct is only removed, the old answer was NNM and stays NNM.

**4. The edited view does not build because of an inline-namespace collision.** This is the session's refusal, not the row's; one route is enough, and translation-unit scope counts too.
```
namespace o { namespace n { int z(); } inline namespace v1 { using ext::E::a; } }
using ext::E::a;
int use() { return int(o::a) + int(::a) + ext::f(); }
```
new namespace `n` in `v1`, remove f: before, every row was QU. On main `ext::f` is still QU, but `o::a` and `::a` are NNM.

**5. Not the gate: a removed namespace-scope unscoped enumerator.**
```
namespace ext { enum V { e = 8 }; }
namespace p { using ext::e; }   namespace q { using ext::e; }
namespace u { using namespace p; using namespace q; }     // u::e
```
rename p -> y, q -> z, remove `V` and `e`: before QU, main NNM. This is WP-5578's changed answer 3 (the target check), so a rule at the gate does not reach it. See ruling 3.

**Split group: impossible (reading).** Every split session is built with an empty `NsCounterfactual`, so the gate never fires there.

**Translation-unit scope never gave QU by its own route (run).** Its shadow does not move, and its route was recorded first in each program tried, so the old code stopped there with NNM.

## (b) The rule

**Rule A.** In a session with entries, at a gated shadow:
1. Record that the row met one.
2. If its using-declaration's namespace moves by rename or re-home (the path comparison of the WP-5242 rule), use the edited namespace as this route's place and go on. If it does not move, stop with NNM.
3. At the single exit of `projected_ref_owner`: QU passes; anything else becomes NNM if a gated shadow was met.
```
match self.ref_owner(row, &mut gated) {
    Err(R::QualifierUnstable) => Err(R::QualifierUnstable),
    _ if gated => Err(R::NotNamespaceMember),
    answer => answer,
}
```
Step 2 replaces the early `return Err(NotNamespaceMember)` in `projected_enum_using_owner`. The route loop and the closed-call loop stay as they are. Estimate: about 30 lines, half of them the path comparison shared with the WP-5242 branch.

**What it reads (reading).**
- For the enumerator: only the namespace layout (`rename_ns`, `rehome_ns`, `new_ns`), never whether a using-declaration, directive or enumeration was removed or added.
- Building the edited view checks that the entries are valid, as for every row.
- Exception, class 3: the *type* half still goes through `projected_owner`, which does read entries for that type. It can only choose between two refusals. See ruling 1.

**Why no Ok is possible.**
- *Reading:* the mark is set exactly where main returns NNM today, and nothing before that point changes. So rows without the mark answer as on main, and rows with it can only leave as QU or NNM. This does not depend on the entry kind, or on whether the row is a chain, an own row, `using enum`, at translation-unit scope or a closed call.
- *Run:* a throwaway prototype on two random sets of 1,000 programs with 14 sessions each. The comparison script asserts for every row that the prototype equals main or differs only as NNM -> QU. It held.

In the second set, gated rows in sessions with entries answered:

| entries | row | before: Ok | main: Ok | rule A: Ok | rule A: QU |
|---|---|---|---|---|---|
| remove | use / own / closed call | 9,967 / 0 / 1,265 | 0 | 0 | 395 / 223 / 14 |
| add | use / own / closed call | 3,915 / 0 / 527 | 0 | 0 | 134 / 96 / 9 |
| both | use / own / closed call | 20,978 / 0 / 2,670 | 0 | 0 | 791 / 444 / 14 |

- The random sets contain no row with a translation-unit-scope route; only the fixed programs cover that (`::a`, and `a` with one or two directives): no Ok.
- `projected_respell_target` and `respell_admissible_projected` on the fixed programs: no new Ok, the reason follows.
- Sessions without entries: identical to main, all 101,749 rows of the two sets.
- Existing `ns_requal_in_place` tests under rule A: 594 passed, 0 failed, 1 ignored. So no landed pin covers F19.

**Restored rows (run).** Rows that were QU before and are NNM on main: 2,170 and 2,123. Rule A restores all but 4 and 3, and those seven are all class 5 (a name `e`).

**Alternatives run on the same sets**, both comparing only gated routes after the refusal:

| rule | old QU still lost | old NNM that becomes QU |
|---|---|---|
| A | 4 / 3 | 0 / 0 |
| S: two *moved* places differ, unmoved routes skipped | 729 / 734 | 220 / 206 |
| B: any two places differ, as in sessions without entries | 723 / 734 | 2,522 / 2,620 |

S and B lose class 3.

**A keeps one oddity of the old code: route order matters.** With three directives (p, q, r) and one namespace not renamed, `u::a` is QU if the two moved routes are recorded before the unmoved one, else NNM. Recorded order was r, p, q: renaming p and r gives QU; renaming p and q, or q and r, gives NNM. S would answer QU in all three.

## (c) `NoEvidence` rows

- Before, `NoEvidence` here meant that the session's edited view does not build. **Run**, second set: 669 sessions have such a row, and all 21,341 rows of those sessions answered `NoEvidence`.
- Variant E keeps every refusal and replaces only an Ok. It differs from the old code only in Ok -> NNM and class 5, and is equally safe (no Ok). The code is the same size.
- E changes 5,515 and 5,369 rows from NNM to `NoEvidence`. It fails one landed pin: `wp5578_gate_refuses_any_remove_or_add_including_unrelated_and_holder_removed`, case "holder class removed".
- **Recommendation: keep NNM (rule A).** E gives the truer reason, but by the brief the client does not distinguish the two.

## (d) QU where the old code did not say QU

**None under rule A (run)**, neither for old NNM nor for old Ok, in both random sets and all fixed programs. In particular:
- p and q renamed to the *same* namespace: old Ok, rule A NNM.
- Only one of p, q renamed, or neither: old NNM, rule A NNM. (A session without entries answers QU here since WP-5578.)

## Corrections to the brief

- "Routes disagree" covers classes 1 and 2 only. Classes 3 and 4 are also old QU rows, and the DONE condition includes them.
- "A split group" cannot occur in a session with entries.
- Class 5 fails the DONE condition as written, unless it is listed as an exception or added to the package.

## Rulings needed

1. **Class 3: may the type half keep reading its own entries?** Recommend yes: it is what every row naming that type does, and only the refusal's reason depends on it. If no, about 725 rows per set stay NNM and are listed.
2. **Rule A or S?** Recommend A: no row moves from NNM to QU against the old code. S has no order dependence, but adds about 210 such rows per set and needs an extra clause for class 3.
3. **Class 5 (removed unscoped enumerator): list or restore?** Recommend listing it as an exception: it is a separate check, WP-5578 announced the change, and it was 7 of 4,293 rows.
4. **`NoEvidence` rows: stay NNM?** Recommend yes (rule A, not E).

## Not run

- The WP-5578 reviewer's random set (1,332 and 6,686 rows); my sets are my own generator.
- Module and precompiled-header units; `--test ns_requal`; lints.
- Main without the prototype: "main" is the prototype binary with its switch off, which takes main's code path and passes main's 594 tests.
- 101 of the 2,000 random programs are ill-formed (ambiguous name) and were skipped. x86_64 only.
