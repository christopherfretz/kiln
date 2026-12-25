# WP-6408: when are an imported unit's instantiations made, and what waits for the importer's end?

**[M]** = measured with the programs in this folder (TABLE.md); **[R]** = only read from the code of b0c20f6321.
"Early drain" = `end_of_imported_unit_instantiations`: at the `import`, make what the imported unit has queued.

**Answer in short.** The proposal (keep a vtable use "emitted elsewhere"; let an entry wait when its definition would be
`POI_LATE`) cures F15 and F16 but does not suffice: X/a and X/d stay wrong. I propose to drop the general early drain.

## (a) What the early drain was for

Only the unit's own instantiations find a friend whose class stands in the unit's private fragment. A specialization is
made once, so if the importer asks for it as well, whose request counts decides the answer. In F1/b the module needs
`call<E>` only through `outer<E>`, which is still queued, so the importer's own request for `call<E>` comes first.
Without the early drain (round 2) F1/b and d are refused, c silently takes the importer's `g` (99 for 11) and e gives a
wrong constant **[M]**. F1/b and c are the *queued* case. F1/d and e are the *immediate* case: a deduced return type or a
constant makes the importer instantiate at the use, before any end of a unit.

## (b) What must wait for the importer's end, by kind

| kind | must it wait? | why |
|---|---|---|
| function | if the unit does not see the template's definition | the importer may still declare what the body finds: F16/a, b, f, g **[M]** |
| class member (function, static data member) | same | F16/c, d **[M]** |
| virtual member | same, through the queue | F16/e **[M]** |
| variable template instance | same; also for its order | X/d, F20 **[M]** |
| vtable use | if the key function has no definition yet | the importer may still define it: F15/a, b, d, e, f; not if it already has (F15/g) **[M]** |
| explicit instantiation | if its template is not defined yet: already waits (`pending_definition_missing`) | **[R]**; one written in the importer after an early-made instance is harmless, X/o **[M]** |
| default argument, member initializer | never an entry of its own; made with the body or class that uses it | **[R]**; if the class is late under a body the unit sees, the unit itself is refused by every compiler, X/k, m **[M]** |
| **entry whose definition the unit sees, but which needs a late one immediately** | **yes** | X/a, d **[M]**: nothing in the entry itself shows it |

## (c) F15 and F16

**Does the proposal suffice? No.** For F15, yes **[R]**: the use stays in the list, with its unit, until the key function
is known. For the F16 programs, X/i and X/j, yes **[R]**: each late definition there is an entry of its own. But in X/a
the entry is `run<S>`, whose body the unit sees:

    template <class T> struct C { static const int v; };               // header, seen by the module
    template <class T> int run(T &) { return C<T>::v; }                // header, required by the module
    template <class T> const int C<T>::v = g(T{});                     // importer, before `import m;`
    constexpr int g(const S &) { return 4; }                           // importer, after it: the right g

`C<S>::v` may be a constant, so it is made *at once* inside `run<S>` and never passes `instantiate_pending`, the only
caller of `module_note_late_definition` **[R]**. Round 3 gives 5 for 4 **[M]**. X/b and X/e, the same programs without a
friend, are wrong too **[M]**: no early drain runs there, so no rule about waiting entries can cure them. They show a second
fault: a late definition made at once is judged from the unit. Marking it `POI_LATE` as well cures b and e **[R]**, but not a
and d: at the import the right `g` is not declared yet, and `run<S>` is already half made. The early drain would have to
know what a body needs before it starts it.

**Proposal: no general early drain; everything stays at the importer's end, as on main.** Four parts, none built yet:

1. *Queued case (F1/b, c).* When an imported unit's instantiation requires an entry that the importer queued and that is not
   made yet, the entry takes over that unit and keeps its place. The unit's entries were queued at the import, so they
   come first **[R]**.
2. *Immediate case (F1/d, e).* Before the importer makes at once a specialization whose arguments name a class of a private
   fragment, drain that unit's entries whose arguments name such a class, and no others and no vtable uses.
3. Every late definition is marked, also one made at once (X/b, e).
4. The filter costs one answer per lookup, see (d).

*Cost and gaps.* Round 2 has no early drain and is right on every F15 and F16 program and on X/a to X/j except h, which
clang refuses **[M]**; its F1/b to e are what parts 1 and 2 must cure. Part 2 runs inside another instantiation, while today's drain requires an
empty stack; that is the hard piece. It misses a body that reaches the class without naming it in an argument, and an entry
that does name it can still meet F16's fault.

*Alternatives to part 2.* Record in the module file what the unit instantiated: exact for module files, but a format change,
and nothing exists when the module is read from source. Or accept the friend whenever the unit still has queued entries:
simple, but it brings back part of main's fault, a friend found where it is not reachable.

## (d) F17: one answer per lookup

`module_poi_misses` runs per candidate; each time it collects the units reached and scans all functions of the name for one
with internal linkage **[R]**. Both depend only on the point of instantiation, the name and the associated namespaces, so they
can be computed once, when the candidates are collected. What stays per candidate is whether one of the units declares it.
At N=1600 round 3 costs 17.66 G instructions against 3.53 G for its base; main itself more than doubles per doubling of N
(1.14 to 3.53 G) **[M]**. The aim is main's curve plus a linear part; not measured.

## (e) F20: is main's order kept?

With the reviewer's proposal, no **[R]**: nothing in F20/a is late, so it is still made at the import. With mine, yes, except for
the entries part 2 moves **[R]**. Round 3's order depends on whether the module has a friend (F20/a against b, c against d)
**[M]**. But "main's order" has changed meanwhile: main at 104082c89 (24 December) prints clang's `0 1 2`, main at 056a620cc1 and later
print `10 12 1`, *with or without* a friend **[M]**. WP-5674 lies between them and is the likely cause **[R]**. The order is
unspecified, but this difference from clang is main's own and needs a decision there.

## For the review to decide

1. No general early drain, with parts 1 to 4? Or the early drain with the two cures, and X/a and X/d accepted as wrong?
2. If part 2 is too much for this package: may F1/d and e stay refused or wrong, as in round 2, under a number of their own?
3. F22 is main's own fault (WP-6765) and not part of this.
