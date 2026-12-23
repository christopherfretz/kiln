# WP-5661, STEP 1: rows per specialization for the qualifier of a dependent member access

Base: main 301d44dbb, no code written for this part. "Measured" = dumped with main's compiler. "Reading" = read in the code, not proven by a run.
The first half (routes on the pattern entry) is a separate report.

## Answer

1. Today `x.legacy::In::Base::m()` gives a row per specialization for `m` only. `legacy`, `In`, `Base` get one only if the specialization finds something else than the definition did, or if the definition found nothing.
2. Proposal: every qualifier component the instantiation has decided gets a row, also when the definition's answer stands. The row says what the same text on an object of the concrete type says: same entity, `found`, routes.
3. The routes need not be computed again: WP-5764 stores the definition's routes on the pattern entry. When the instantiation confirms the definition, those are the row's routes. This part should be built on WP-5764.
4. The pattern row stays as it is, without a proven route.
5. Cost: no added row in four standard-header configurations, at most 80 rows beside 38051 in the corpus files that have such a form. Time was not measured.

## (a) What exists today (measured, C++20)

Object `x` of type `T`, `D` derived from `legacy::In::Base`. "control" = the same text in a plain function with a `D`.

| form | rows for the qualifier with `spec=g<D>` | control |
|---|---|---|
| `x.legacy::In::Base::m()`, `(&x)->...`, data member `v`, static `s`, `template f<int>()`, `In::template TB<int>::t()` | none | all components, with routes |
| `x.legacy::TD::m()` (typedef), `x.legacy::Base::m()` (using-declaration), `x.AN::NA::Base::m()` (namespace aliases) | none | routes; for the using-declaration `found=legacy::Base` |
| `this->...` into a dependent base, member of a class template, generic lambda, default argument | none | routes |
| two specializations `g<D>`, `g<D2>` | none; one row of `m` for each, no duplicates | |
| `x.legacy::...`, and the class has its own `legacy` | all components, the class's entities, no routes | the same: equal already |
| `x.Mine::m()`, found only in the class | one, no route | equal already |
| nothing found at the definition | rows already | |
| `x.Base::m()`, a using-declaration at the definition, the injected-class-name in the class, same entity | none; the pattern row says `found=Base` (the using-declaration) | no `found`, NO route |
| `x.legacy::...`, ambiguous in the class (an error) | none; `m -> (unresolved)` | |
| `x.legacy::In::Base::~Base()` | none, not even for the destructor | `Base` as nns, `~Base` as member and as type |
| `x.::legacy::In::Base::m()` | none; the pattern has proven routes already | routes |
| `x.U::m()`, `U` a template parameter | none; `U` names the parameter | not comparable |

The row `x.Base::m()` is the trap: same entity, but the class's own name was used, not the using-declaration. Copying the definition's answer there would prove an import used that is not used.

## (b) Proposed rows

At instantiation `relook_member_root` looks the first name up in the object's class (this runs today, records on or off). It has three results:

1. **The class has no such name.** The definition's answer stands. New: a row for every component with the pattern entry's entity and `found`; routes = the definition's routes that WP-5764 stores (`def_only_routes`), now proven for this specialization. An incomplete or ambiguous record gives a row without routes.
2. **The class has it and it is the same entity** (`was == Some(c)`). New: a row for the first component with what the class lookup found (no `found` unless the class has a using-declaration), its naming class, no routes. Later components as in 1, looked up in that entity.
3. **The class has another entity.** As today.

Further:
- One row for each entry and specialization; the code must run where `note_written_spec_qualifiers` runs today, so repeated instantiation adds nothing.
- Destructor: that path does not look the name up in the class today (reading: only `member_qualifier`). a6 of the first report shows the consequence. Rows for it need that lookup first; I propose to leave it out here and take it with the defect package.
- Ambiguous in the class: one `(unresolved)` row for the first component. It is an error program; optional.
- `U::`: no row. The pattern entry and the specialization's arguments say it.
- `::`-rooted: no row. The pattern's routes are proven.
- Local-class and member-class objects: kiln does not look the name up again there (the defect in the first report). They get no rows until that is fixed: a row would state what kiln did, which clang does not do.

Boundary to state in the spec: if the namespace gets a new `Base` between the definition and the instantiation that hides a using-directive's (k1 with an object of type `T`), clang takes the new one, g++, kiln and the standard the old one. The row says what kiln did.

## (c) Queries (reading)

- Requalification takes a pattern entry, not a row. It answers `DependentMemberQualifier` for these sites, and keeps doing so: the rows do not change it.
- The queries by row (`using_declaration_routes`, `using_directive_witnesses` take a `SpecRefId`) can answer for the new rows, since they carry entity, `found` and routes. That is what proves an import used.
- Rename: the client finds the site by the pattern entry and checks that every specialization's row names the same entity. A template with no instantiation in the unit has no rows: "no row" is not "unused".
- If the client wants requalification itself to use the rows, that is a separate, larger change. Question for the client.

## (d) PCH, modules, formats

Measured on main with a program that has one specialization of each kind: the rows of today are the same in text, PCH and module (instantiated in the importer).
The new rows use the same table and need no new field. But their presence gets a new meaning: "no row" from an older file would mean "not recorded". I propose a version step for both formats so that such files are rejected, and ask for the numbers. Without a step, a new reader of an old file sees fewer rows, never a wrong one.
With keys on, the rows go into the substitution keys as well (`push_written_spec` writes both), so key dumps, goldens and per-test ceilings can move.

## (e) Cost

Rows (measured by counting sites in main's dumps, upper bound = components x specializations):

| input | rows per specialization today | added at most |
|---|---|---|
| 10 standard headers + a small `main`, libstdc++, C++20 / C++26 | 17455 / 24879 | 0 / 0 |
| the same, libc++, C++20 / C++26 | 14485 / 15579 | 0 / 0 |
| 177 corpus files with a qualified member access | 38051 | 80 (17 files, 66 sites) |

52 of the 177 files end with an error (most are tests of invalid code; 7 need a module or another setup); their rows are counted as far as they were dumped.
The headers do have qualified dependent members (24 in the libstdc++ C++26 dump), all with a type-valued qualifier (`this->_Base::operator=`), which is not touched.
Records off: the lookup in the class runs today already; the new code sits behind the existing "records on" test. Reading, not measured. An instruction count with records off and on is part of the implementation.

## (f) Size

- `relook_member_root` returns which of the three results it had instead of `None`: about 40 lines.
- `note_written_spec_qualifiers` writes the rows and takes the stored routes: about 60 lines.
- Spec 18.9.1 ("a specialization whose class has no `acme` adds no qualifier rows" is reversed), 18.16.
- Tests: one pair pattern/control for each form in (a), PCH, module, two specializations, a specialization made only in the importer. Goldens such as `spec-member-qualifier-object-class.refs` change by added rows only.
- Writing is minutes to an hour; builds, the corpus comparison, gates and golden refresh on two architectures set the elapsed time. Not measured here.

## Rulings needed

1. Rows as in (b), including the first component without a route when the class supplies the same entity?
2. Destructor, local-class and member-class objects: leave them to the defect package (my proposal)?
3. A version step for PCH and module image, and the numbers?
4. Order: after WP-5764 and after the first half?
5. For the client: is it enough that the queries by row answer, or must requalification use the rows?
