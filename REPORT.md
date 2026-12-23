# WP-5770 step 1: report (no product code written, no cargo build)

Host x86_64, 2026-12-23. RUN = output of a program or probe; READING = source text of the worktree at d9153d102 (WP-5764's head).
Not covered: aarch64.

Flags. Programs: `<compiler> -std=c++NN -w f.cpp -o f && ./f`, compilers clang++-22, clang++-19, g++-14, g++ 16.1 (g++ 16.1,
), kiln main 301d44dbb with and without `-fclang-compat=19`, WP-5764 head (bin-h). NN = 17, 20, 23 unless said.
"kiln" = all three kiln runs, which always agreed. "g++" = 14 and 16.1; g++-13 ran only on the two client programs (C++17).
Dumps: `-std=c++20 --target=x86_64-unknown-linux-gnu -fsyntax-only -w -fkiln-written-refs -fkiln-dump-written-refs`.
Queries: WP-5764's probe zz_requal_all.rs built on main (zz-main.bin) and on its head (zz-head.bin), C++20, levels 22 and 19.

## A. Which query gives `Ok([])` for `l.In::IB::m()`

It is `respell_admissible`, target = global scope, unrooted, replaced = 0: "is the text as it stands still right". RUN: Ok([]) for rows `In` and `IB`.
But the Ok is wider than the brief says. RUN, unedited session: row `In` has 6 Oks (owner; projected 0 unrooted and rooted; as-is 0; target 0 unrooted and
rooted). Row `IB` has owner, as-is 0, and with replaced = 1 projected and target, unrooted and rooted. So projected and rooted do NOT refuse in general.

Why Ok (READING, crates/kiln_driver/src/requal.rs): `check_spelling` (2802) -> `original_found_set_with_selection` (4765) repeats the lookup of the first
name in the namespaces around the DEFINITION. Nothing there looks at the object's class. The one guard, `is_dependent_member_qualifier` (~2230),
fires only when the access is a node with a type-dependent object. `l` of a local class L is not type-dependent, so the guard is silent.
Why the others refuse (READING + RUN): `QualifierUnstable` there is about the proposed path, not about the class. replaced = 0 with a prefix writes
`In::In` / `legacy::In` against global scope; the path does not exist or names something else. With the right `replaced` the same queries are Ok.

## B. Queries x forms on main (RUN; level 19 = level 22; WP-5764 head = main on every one of these rows)

"The nine queries" is not defined in code or brief. I ran 13 answers per row: own = `projected_ref_owner`; p = `respell_admissible_projected`;
a = `respell_admissible` with global scope as target; t = the same with the new namespace as target; first digit = components replaced (0/1), second = rooted (0/1).
NOT run: `requal_admissible`, `respell_admissible_written`, `projected_respell_target` (READING: the first two go through `check_spelling`.
`projected_respell_target` (2641) does NOT for a row that names a namespace: `projected_spelling_target` (2702) answers without the dependent-member guard, so a
namespace first component such as `t.legacy::` can get an Ok target there. Part (c) must cover it; it needs a run once a build is allowed).
none = unedited session; split = `legacy` moved to a new namespace. DMQ = DependentMemberQualifier. Rest = every other query refuses.

| form (object's class has a dependent base unless said) | Ok, none | Ok, split | rest |
|---|---|---|---|
| `l.In::IB::m()` row In | own p00 p01 a00 t00 t01 | own a00 | QualifierUnstable |
| `l.In::IB::m()` row IB | own a00 p10 p11 t10 t11 | not separated from row In in my table | QualifierUnstable |
| `l.AL::m()`, `l.AL::d`, `n.AL::m()` nested class, `l.Base::m()` injected name | own p00 p01 a00 t00 t01 | own p00 p01 a00 | a01 QualifierUnstable, replaced 1 UnsupportedForm |
| `l.template TB<int>::m()`, `l.IB::` via using | own a00 | own | QualifierUnstable, QualifierGlues |
| `this->AL::m()` primary, partial specialization, member class template; `c->AL::m()` in a friend of each (friends: unedited session only for the last two) | own | own | NoEvidence, UnsupportedForm |
| `AL::template f<T>()`, `AL::o(t)` (overload set, dependent argument), any object | - | - | DMQ, own included |
| `t.AL::m()`, generic-lambda object, `(&l)->IB::`, `l.AL::~AL()` | - | - | DMQ |
| `l.L::m()` | - | - | NotNamespaceMember, NoEvidence |
| template first: `d->X<In::Tg>::k()`, `d->X<Tag>::k()`, object of dependent type | - | - | DMQ, own included |
| template first: `l.X<Tg>::k()`, `l.X<T>::k()`, `k->X<Tg>::k()` nested class | own p00 p01 a00 t00 t01 | own p00 p01 a00 | a01 QualifierUnstable, replaced 1 UnsupportedForm |
| template first: `this->X<Tg>::k()` primary, partial specialization; `c->X<Tg>::k()` friend | - | - | InjectedClassName, own included |
| rooted `l.::legacy::AL::m()` | Ok as a rooted name | Ok | sound: every compiler prints 1 |
| client 1 `k->AL::m()`, and the client 2 form (NO dependent base) | own p00 p01 a00 t00 t01 | own p00 p01 a00 | as `l.AL::m()` |
| local class with non-dependent bases; plain class; current instantiation without dependent base | same Oks | same | sound, must not move |

Also Ok like `l.`: `p->` on a pointer to such a class, a captured `l`, a dependent base reached through another base.

### Template-first form (added by the 15:24 ruling; b.cpp of lead-defects/wp-5764-qualifier-args)

RUN, dump, main and WP-5764's head, 22 and 19: `X` at 4:44, 5:44, 7:13, 8:13 has no `routes=` and no `def-only=`; at 10:77 and 11:12 (`this->`) `how=injected`.
`In` and `Y` of `l.In::Y<...>` (line 9) do have a def-only record on the head. The argument (`In::Tg`, `Tag`, `T`) changes nothing on either build.
In b.cpp itself `X` is in the global namespace, so the `l.X<...>` rows are Ok also as-is rooted (a01); the table shows it in a named namespace.
RUN, behaviour: 60 programs (p/x, x.txt): objects `d->` dependent, `l.`, nested `k.`, `this->` in a primary and in a partial specialization; T with no `X`, an alias
template `X`, a member template `X`, one from a base of T, a typedef `X`, a function `X`; arguments `In::Tg` and `Tag`; C++17, 20, 23. All print 1 (the
definition's X) on clang 22/19, g++ 14/16.1 and kiln. With the `template` keyword g++ rejects some (section D).
Where it is recorded (READING): crates/kiln_parse/src/parser.rs 3708-3710 parses the argument list with the member-qualifier state set aside and put back, and 3781 calls
`Sema::note_written_nns` (crates/kiln_sema/src/written_refs.rs 1326), which computes the site at ~1347 and stores it in `dep_member_nns_entries` at 1391. So the
site is known for `X` however its arguments are spelled; the row only gets no route. The design in G keys on that map, so this form is covered. By reading, not by a run:
the map is not in any dump.
Consequence for the record: `X` is nearly always FOUND in the class, as the injected class name of the base `X<Tg>`, and two such bases make a plain lookup ambiguous.
Before `<` the injected names all mean the template ([temp.local]), so the record must report "found, same template" there, not Ambiguous.

## C. The two client programs (RUN, C++17, 20, 23 the same)

Client 1:
```
#include <cstdio>
namespace legacy { struct Base { int m() { return 1; } }; using AL = Base; struct OB { int m() { return 2; } }; struct Rd { using AL = OB; }; }
using namespace legacy;
template<class T> struct Q { struct K : Base {}; int g(K* k) { return k->AL::m(); } };
template<> struct Q<int>::K : Base, OB, Rd {};
int main() { Q<int>::K k; Q<char>::K kc; std::printf("Q<int>=%d Q<char>=%d\n", Q<int>().g(&k), Q<char>().g(&kc)); }
```
clang 22, 19: `Q<int>=2 Q<char>=1`. g++ 13, 14, 16.1 and kiln: `Q<int>=1 Q<char>=1`. With `k->::legacy::AL::m()`: `1 / 1` everywhere.

Client 2:
```
#include <cstdio>
struct OB { int m() { return 50; } };
namespace legacy { struct B { int m() { return 4; } }; }
struct Hides : OB { struct legacy { typedef OB B; }; };
template <class T> struct A { struct P : legacy::B {}; static int g() { P p; return p.legacy::B::m(); } };
template <> struct A<int>::P : Hides, ::legacy::B {};
int main() { std::printf("A<int>=%d A<char>=%d\n", A<int>::g(), A<char>::g()); }
```
clang 22, 19: `A<int>=50 A<char>=4`. g++ 13, 14, 16.1 and kiln: `4 / 4`. With `p.::legacy::B::m()`: `4 / 4` everywhere.

Dump (RUN): client 1's `AL` row has `udir=legacy` and NO `routes=` and no `def-only=`, on main and on WP-5764's head. So "an ordinary route answers" is not
exact, and the record must not be keyed on routes or on `def-only`. Client 2's `legacy` row: nothing on main, `def-only=templated-class,base=no` on the head.

## D. Forms and compilers (RUN, 17 = 20 = 23; `UN` forms, overload sets and `dd_*` at 20 and partly 17)

T is None / Hides (own member of that name) / Deep (from a base of T) / Same (same entity). Not found, or same entity: 1 everywhere, every compiler.
Found and different, by object:

| qualifier | clang 22 = 19 | g++ 14 = 16.1 | kiln |
|---|---|---|---|
| `AL::m()`, `In::IB::m()`, `legacy::AL::m()`, `In::template TI<int>::m()`, `AL::template f<T>()`, `AL::d`, `UN::m()` | `l.` `p->` `n.` `t.` base-of-base, captured, generic lambda = 2; `this->` = 1 | all 1 | only `t.` and generic-lambda object = 2 |
| `TB<int>::m()` (template-id first) | 1 | 1 | 1 |
| `template TB<int>::m()` | 1 | REJECTS `l.` `p->` `n.` `t.` ("lookup of 'TB' ... is ambiguous") | 1 |
| `AL::~AL()`, `::legacy::AL::m()` | 1 | 1 | 1 |
| T has a FUNCTION `AL` | 1 | 1 | 1 |
| T's `AL` ambiguous; `Base::m()` with another `Base` in T | rejects, `this->` 1 | 1 | rejects only `t.` |
| T's `AL` private | rejects, `this->` 1 | 1 | rejects only `t.` |

`this->AL::m()` with the base written in the class: primary, `(*this).`, out of class, friend, partial specialization, its friend, member class template,
its friend, member class: 1 for every compiler and kiln (dd_*_direct; also this-hiding/t17, t20, t23.txt).

Text. C++17/20 [basic.lookup.classref]/4: the name after `.` or `->` "is first looked up in the class of the object expression and the name, if found, is used".
C++23 [basic.lookup.qual.general]/3: such a name is not looked up in its context at once when the context "either is dependent and is not the current instantiation";
[temp.dep.type]/5.4, 6 cover the current instantiation (a dependent base and nothing found = dependent). Which binding is right is WP-5595's.

### kiln calls the wrong function (known family of WP-5595; the triggers below are new)

```
#include <cstdio>
namespace legacy { struct Base { template<class U> int o(U*) { return 1; } int o(int) { return 1; } }; using AL = Base; }
struct OB { template<class U> int o(U*) { return 2; } int o(int) { return 2; } };
struct Hides : OB { typedef OB AL; };
namespace legacy {
template <class T, class U> struct S;
template <class T> struct S<T, int> : T, Base { int g(T *t) { return this->AL::o(t); } friend int frs(S *c, T *t) { return c->AL::o(t); } };
}
```
Whole program: p/ovl.cpp. RUN with T = Hides, C++17 and 20: clang 22/19 and g++ 14/16.1 print 1 for `this->` / `c->` in the primary, friend, partial
specialization, its friend, member class template, its friend. kiln prints 2 for all but the primary. The same with `AL::template f<T>()`, and when Base is reached
only through T (p/dd_*_thru.cpp; g++ rejects dd_3_thru). READING: these are `CXXDependentScopeMemberExpr` nodes; `pattern_object_dependent` (exprs.rs 3177)
calls the object dependent and `relook_member_root` (3243) looks the name up again. Nothing wrong was found outside this family.

## E. What kiln does at the instantiation (READING, crates/kiln_sema/src/templ/subst/exprs.rs)

- Resolved access (`subst_member_expr` ~1952): NO class lookup. `member_qualifier` (~2030) substitutes the definition's qualifier. Per specialization, answer reused.
- Dependent-scope access (`subst_dependent_scope_member_expr` 2151): looks the first name up in the object's class for each specialization, only when
  `relook_applies` (3213): dependent-type object, partial specialization, member class template, friend. Local and nested classes are "Known" and are not looked up.
- `member_nns` (~3070): a name NOT found at the definition is looked up in the class.
So for every row of this package except the wrong-code family, the wanted lookup is not made today; the record has to make it.

## F. Part (d): the premise does not hold on main

RUN: every form where kiln rebinds already answers DependentMemberQualifier for ALL 13 queries, owner included. The rows whose owner is Ok
(`this->AL::m()`, `c->AL::m()`, base written) are `MemberExpr` rows; kiln never rebinds them (READING) and every compiler prints 1 (RUN).
The friends of the partial specialization and of the member class template answer the same: owner Ok, all else refused (q/r6-main).
Refusing these owners would drop sound answers. Ruling 1.

## G. Design of (b)

Where. After the access is rebuilt, in `subst_member_expr`, `subst_dependent_scope_member_expr` and the destructor paths. By then the access itself has completed
the class. The lookup is `Ast::lookup_in_class_core` (kiln_ast/src/lookup.rs:1295) with `require_complete_bases`: takes `&self`, so it cannot instantiate,
complete or mark anything, and reports an unknown base. `Sema::lookup_in_class` (1680) must not be used: it records read marks.
Which rows. WP-5764's `dep_member_nns_entries` holds the site of each such first component, with or without a route or def-only record, but only during the
parse; it must be kept. Also needed: ExprId -> row, because the
existing pattern-node map skips resolved member accesses; it must be copied on partial substitution.
Row: (entry, specialization, class looked in, outcome).
- NotFound; Found{entity, same-as-definition}; Ambiguous{entities}; NotKnown{reason: object still dependent / class or base incomplete / access failed}.
- Private members count as Found (clang rejects them). A template-id's name is looked up too (g++ does it for `template TB<int>`).
- `same` compares the type named (for a template-id, the template), not the declaration. It is needed: an injected class name (`l.Base::m()`) is always found.
- Rows of a failed deduction are dropped with `specs()`.
Storage: a table of its own beside `specs()`, not a field of `DefOnlyRoutes` (client 1 has no such record).
Read: `object_lookups(entry)` -> rows + state Complete / Incomplete / NotASite. Dump token `obj-lookup=<class>:<outcome>` on the specialization's line.
PCH, module image, replayed module: carry the table and both maps like `spec_nodes`; a reader without them answers Incomplete. PCH FORMAT and IMAGE numbers needed.

What a client must do. Only NotFound, or Found with same, allows a respelling. Ambiguous, NotKnown, Incomplete: refuse. A site with NO row means no instantiation
was seen: not evidence. Merge all units, and compare the image BEFORE and AFTER: NotFound for `AL` says nothing about a NEW first component (`l.acme::AL::m()`
looks up `acme`). A rooted spelling avoids the lookup in every compiler run here.

One commit series on WP-5764's head: yes.

## H. Design of (c)

One check shared by `projected_ref_owner` and `check_spelling`, keyed on the kept site, unrooted rows only, with a new reason word: `DependentMemberQualifier`
says the object is type-dependent, which is false here. Proposal: `ObjectClassLookup`.
Refuse: object's class has a dependent base (yes or unknown), object not the current instantiation. Keep Ok: rooted; `this->` / current instantiation with a written
base; `l.TB<int>::m()` without `template`. Refuse `l.template TB<int>::m()` (g++ rejects it for some T).
Gap: both client programs have NO dependent base, so this rule leaves their wrong Ok in place, while the brief also says answers with non-dependent bases must
not move. Ruling 2.

## I. Size and cost

RUN (count from the text of main's all-headers dumps, C++23; `Nns` rows only, destructor type names not counted): libstdc++ 14: 11 first components of a member-access
qualifier among 25,078 `Nns` rows (shared_ptr.h 8, hashtable_policy.h 2, regex.h 1). libc++ 19: 1 of 21,042 (regex 4217). No specialization lines exist at those
places in these units, so I EXPECT about 0 record rows there. A unit that uses shared_ptr assignment gets one row per specialization.
NOT measured: instructions and peak, flags off and on; that needs a build. Flags off the plan is one branch per rebuilt member access.
Time (ESTIMATE, mine, lanes free): 3 to 4 hours to a gated head. Writing code and tests is well under an hour of it; the rest is builds and gates. Basis:
WP-5764's logs today, first build 22 min, gates from 14:46 to 15:21 with the kiln_driver tests still to run. Each rework that reruns all gates: 1 to 1.5 hours.

## J. What depends on WP-5764 still changing

`def_only_site`, `DefOnlyObject`, `dependent_base_answer` and `dep_member_nns_entries` (names and rules), and its format numbers (PCH 362, IMAGE 238). Its tests
and documentation do not matter here. If the site rule changes, coverage of (b) and (c) changes with it.

## K. Rulings needed

1. (d): keep the owner Ok on `this->AL::m()` / `c->AL::m()` with a written base (all compilers agree)? I propose yes, with a test that pins the refusals that exist.
2. Client programs (member class of a template, no dependent base): refuse all such rows, or only when this image's record has a specialization with Found-different,
   Ambiguous or NotKnown? I propose the second: main's sound answers stay. It cannot see a specialization in another unit; the client's merge must.
3. The reason word (`ObjectClassLookup`).
4. Which nine queries the table means.
5. PCH FORMAT and IMAGE numbers.
6. Row semantics: private = Found; Ambiguous its own word; `same` bit added to `found <entity>`.

## L. Not proved, not run

aarch64; g++-13 beyond the client programs; that client 1's `AL` and the template-first `X` are in the site map (READING); the three queries named in B; cost; importer and PCH (READING only); a module unit; the retained maps (design only).
Results: f2.txt (ignore its form 04, a flawed program), f3.txt, x.txt, q/r6-main, q/r7-main, q/r7-head, q/t4.22, q/t4.19, q/t5.22, q/t5.19.
