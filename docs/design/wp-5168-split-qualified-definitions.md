# Qualified definitions of a moving entity in a split session (WP-5168)

The requalification API certifies the spellings of a namespace move
`legacy` to `acme` in which only some members move (a split session,
`RequalSession::with_retained_openings` and `with_split_segments`). A member
that moves can be defined outside every opening of `legacy`, with a
qualified declarator-id:

```cpp
// h.h
namespace legacy {
struct PassRegistry {};
void initializeDomPass(PassRegistry &);   // stays
int moving();                             // moves
}
// dom.cpp
#include "h.h"
void legacy::initializeDomPass(PassRegistry &) {}
int legacy::moving() { return 0; }        // wanted: int acme::moving()
int main() { legacy::PassRegistry r; legacy::initializeDomPass(r); return legacy::moving(); }
```

The declaration of `moving` goes to `acme`. Its definition is not in any
opening, so no segment carries it, and today every spelling of its
declarator-id refuses (`QualifierUnstable`): the session has no edit for a
program that needs exactly one, `int acme::moving()`.

This design states one rule (rule Q): **a declaration written outside its
namespace follows its entity.** The client passes nothing for it. The
projection that the split session already has answers the declarator-id,
and the names inside the definition are looked up from the entity's
projected namespace, as the edited program looks them up. It is the same
mechanism for every qualified declaration form, for a nested root (WP-5164)
and for a plan that divides one opening or renames whole openings.

A prototype of the rule is in
`wp-5168-split-qualified-definitions.prototype.diff`. Every claim below that
says "prototype" was run on it for the dialect baselines 19 and 22, and
every edited source it names was compiled by clang 19 and clang 22, which
agreed on every case.

## 0. Decisions

1. **No input from the client.** A qualified declaration cannot introduce
   an entity (`[dcl.meaning]`): it names one that an earlier declaration put
   into a namespace. Its side is therefore not a choice. The entity's
   projected owner is already computed from its owning declarations and
   already ignores declarations written elsewhere; a placement or a segment
   for the definition would be a second, possibly contradicting, statement
   of the same fact.
2. **Rule Q.** In the projection, the namespace of a declaration written
   outside its semantic namespace is the projected owner of the namespace
   member it belongs to. Nothing else changes: the text stays where it is,
   and the scopes before the declarator-id stay lexical.
3. **The declarator-id is certified by the session's ordinary queries.**
   The refusal "a declarator owned by a destination namespace is unowned"
   is removed. A declarator is owned when the namespace it names in the
   projection holds an earlier declaration of the entity and the namespace
   at the site encloses it. `int acme::moving()` certifies, in all three
   declarator forms.
4. **Every qualified declaration form is covered by the one rule**
   (section 3): functions, variables, static data members, member functions
   and member classes of a moving class, class and enumeration definitions,
   templates and the out-of-line members of class templates, explicit
   specializations and instantiations, and friend declarations.
5. **Names in the definition are ordinary rows.** After the declarator-id
   the definition is, for lookup, moved text. A name that still means the
   same certifies as written; a name of a member that stays refuses as
   written and certifies with its projected spelling (`legacy::Keep`); a
   name with no certified spelling refuses, and that row is the site that
   keeps the entity from moving. The declarator's certificate covers the
   declarator-id only (section 4).
6. **An entity that stays is untouched.** Rule Q is the identity for it:
   `void legacy::initializeDomPass(PassRegistry &)` certifies as written,
   declarator and parameter list, as it does today.
7. **Mixed sessions** (section 6): redeclarations in openings and outside
   compose; owning declarations on both sides refuse per row; a definition
   written inside the root on the wrong side refuses and is repaired by the
   plan; a namespace alias of the divided root is respelled; a
   using-directive needs nothing new.
8. **One mechanism with WP-5164.** Open question 6 of that design is
   decided: the split session answers the declarator-ids of moved members.
   Step 6 of its plan ("declarator queries with a root") is replaced: no
   root forms of the in-place declarator queries, no root in
   `OpeningLookup`. Rule Q with the root of rule R is the mechanism, and
   the short forms go through rule W (section 7.1).
9. **The in-place declarator family is frozen**, then re-expressed as views
   of a whole-opening split session in a step of its own, gated by its
   existing suite (section 7.2).
10. **Composition with WP-5162 and WP-5160** needs no new rule: an
    undefined owner is rule S2, a row in a definition without an owner is
    rule S4, and a directive or alias that names the divided root keeps
    naming the retained part (rule K-2, rule A).

## 1. The gap

### 1.1 What the example gets today

With the header opening cut before `int moving();` and the destination
`acme`, for both baselines:

| row | as written | projected owner | projected spelling | declarator forms |
|---|---|---|---|---|
| `initializeDomPass` (declarator) | certified | `legacy` | `legacy` | `legacy`, all three |
| `PassRegistry` (its parameter) | certified | `legacy` | `legacy` | |
| `moving` (declarator) | `QualifierUnstable` | `acme` | `QualifierUnstable`, rooted and unrooted | `QualifierUnstable`, all three |
| `moving` (the call in `main`) | `QualifierUnstable` | `acme` | `acme` | |

The owner query already says `acme` for the declarator row. The spelling
queries refuse it.

### 1.2 Where the refusal comes from

1. **Ownership.** `NamespaceLookupAt::declarative_ownership_at` answers
   `Unowned` for every declarator whose owner is a destination namespace
   of a split. The session's contract says so: "an earlier owning
   declaration must remain in the retained namespace". The rule was written
   for a declaration that stays and was never given its other half.
2. **Scope.** `OpeningSplit::site_scope` places a site of a declaration
   written outside its semantic namespace in the namespace the declaration
   was a member of *before* the edit: the retained part. If the declarator
   were certified with nothing else changed, the names of the definition
   would be judged from `legacy`, which is wrong in both directions: a name
   of a member that stays would certify as written although the edited
   program no longer finds it, and a name of a sibling that moves with the
   entity would refuse.
3. **Classes and tags.** A member declarator of a class whose every
   declaration moves refuses in `check_member_class_placement`; a qualified
   class or enumeration definition refuses because
   `check_tag_definition_namespace` compares the proposed namespace with
   the written one by identity.
4. **A second projection.** The three in-place declarator queries
   (`respell_out_of_line_in_place`, `respell_namespace_declarator_in_place`,
   `respell_member_declarator_in_place`) certify such declarators for a
   rename of whole openings, without a plan, in a projection of their own
   (`OpeningLookup`). They refuse a split session, know only the outermost
   namespace, and accept only non-template function and variable
   definitions and member definitions.

## 2. Rule Q

### 2.1 Terms

`T` is the unit as written and `P` the projection of the plan, as in the
sibling designs. For a declaration `d`:

- its *lexical namespace* is the part of `P` that holds its text: a
  retained part, a destination namespace, or a namespace the plan does not
  touch (`OpeningSplit::decl_scope`);
- its *semantic namespace* is the namespace it is a member of in `T`,
  through its classes and functions;
- its *namespace member* `m(d)` is `d` when `d` is a member of a namespace,
  and otherwise the outermost class, function or variable that contains it
  and is one: the class of a member definition, the function of a local
  class, the variable of a lambda in its initializer;
- `d` is *written outside* when the namespace its lexical namespace
  projects from is not its semantic namespace. Every declaration with a
  qualified declarator-id, class-head-name or specialization target that is
  not written in its own namespace is one, and so is everything declared
  inside such a declaration;
- the *owning declarations* of an entity are its declarations that are not
  written outside. `owner(e)`, the projected owner (WP-4735), is the
  lexical namespace they share. It is undefined when they disagree
  (`SplitRedeclaration`) or one of them is unplaced (rule D of WP-5162).

### 2.2 The rule

> **Q.** In `P`, the namespace of a declaration `d` that is written outside
> is `owner(m(d))`.

The namespace of a declaration is what the projection hands to every
lookup that starts in that declaration, and to nothing else. So rule Q
moves, with the entity:

- the scope of every name at or after the declarator-id: the parameter
  list, a trailing return type, the exception specification, default
  arguments, the initializer of a variable, the base clause and the member
  specification of a class, the body;
- the scope of everything nested in the definition: local classes, lambdas,
  the bodies of member functions defined in an out-of-line class.

It does not move the text, and it does not change the scope of what is
written before the declarator-id (the decl-specifiers, a leading return
type, the template-head, the nested-name-specifier of the declarator-id
itself). Those are looked up where they are written
(`[basic.lookup.unqual]`), and the driver's scope model (`scope_set`)
already separates the two: a row before the declarator-id is handed the
lexical opening, a row at or after it is handed the declaration. Rule Q
changes what the projection answers for the declaration, not which rows
ask.

When `owner(m(d))` is the namespace that `d`'s semantic namespace is
retained as, the rule is the identity: this is what the projection answers
today for every declaration written outside (section 5).

When `owner(m(d))` is undefined, `d` has no namespace in `P`, and every
lookup that starts in it refuses (section 6.2).

### 2.3 Why the client passes nothing

A plan places text: segments of openings. A definition written outside
every opening has no segment, and one might ask the client for a placement
instead. That would be wrong for three reasons.

- `[dcl.meaning]` ties the declaration to an entity that is declared
  already. If the entity's owning declarations go to `acme`, the only
  well-formed reading of the definition is as a member of `acme`: with the
  declarator `legacy::moving` clang reports "out-of-line definition of
  'moving' does not match any declaration in namespace 'legacy'". There is
  one answer, and the session can compute it.
- The projected owner already ignores declarations written outside when it
  decides where an entity lives. A placement for one of them could only
  agree with it or contradict it.
- The definition's text does not move. A placement means "this text is
  written there"; here nothing is written anywhere else. Only the
  declarator-id changes.

The client does have one obligation that the plan can break: the site of
the definition must be in a namespace that encloses the entity's projected
namespace (section 2.5). For a definition at global scope that always
holds.

### 2.4 The declarator-id

A declarator row (`Redecl`, `SpecTarget`, or the `Elaborated` row of a
qualified friend) is certified by the queries that certify it for an entity
that stays: `respell_admissible`, `respell_admissible_projected`,
`respell_namespace_declarator_admissible` and
`respell_member_declarator_admissible`. Their declarative check
(`declarative_ownership_at`) asks, in `P`:

1. which namespace the spelling names (the proposed qualifier, resolved at
   the site in its lexical namespace);
2. whether a declaration of the entity is a member of that namespace
   before the site (`[dcl.meaning]`, `[namespace.memdef]`);
3. whether the lexical namespace at the site encloses it.

None of these is specific to a retained namespace. With the refusal of 1.2
(1) removed, the destination passes 2 because its membership is the moved
segments, in translation-unit order, and passes 3 at every site outside
the root.

As written, the declarator `legacy::moving` fails 2: `legacy` names the
retained part (it still has a first member, rule K-2), and the retained
part does not declare `moving`. So the as-written query keeps refusing,
which is what tells the client that this row needs its edit, and the
projected spelling `acme::moving` certifies.

A declarator whose qualifier is not a path to the namespace can stay as
written. With the whole of `legacy` renamed and a using-directive for the
destination in the edited unit,

```cpp
using namespace legacy;            // respelled: using namespace acme;
Box<int> vfs::f() { return {7}; }  // vfs is found through the directive
```

the declarator `vfs::f` certifies as written in the prototype: `vfs` names
`acme::vfs` through the directive of the edited unit, and `f` is declared
there. Clang accepts the edited unit. This is the one expectation of the
existing suites that the rule changes (section 8.2).

### 2.5 The site

`[dcl.meaning]` requires a qualified declaration to be written in a
namespace that encloses the member's namespace. The namespaces that
enclose the root and are not the root enclose the destination, for the
top-level rename and for a nested root (WP-5164, section 7.4). So every
site outside the root openings stays valid.

A site inside the root can lose its enclosure:

```cpp
namespace legacy {
struct Keep {};
namespace sub { int deep(); }      // moved segment: acme::sub
}
namespace legacy {                 // retained
int sub::deep() { return 0; }
}
```

The definition is in the retained part of `legacy`, which does not enclose
`acme::sub`. Clang: "cannot define or redeclare 'deep' here because
namespace 'legacy' does not enclose namespace 'sub'". The declarator
refuses (`QualifierUnstable`, every spelling; prototype), and the repair is
in the plan: this definition is text of an opening, and the client puts its
segment on the entity's side. The mirror case, a definition in a moved
segment for a member of a namespace that stays, refuses the same way.

## 3. Declaration forms

One rule, one check per form. "Edit" is what the client writes; the
session certifies it with the query named. All rows are prototype answers,
equal for both baselines; the edited sources compile with clang 19 and 22.

| written outside, entity moves | row | as written | certified edit | forms: unrooted, parenthesized rooted, trailing return |
|---|---|---|---|---|
| `int legacy::moving(Keep, Mv) {..}` | `Redecl` | refused | `acme::moving`, `::acme::moving` | all three |
| `auto legacy::helper() -> Mv {..}` | `Redecl` | refused | `acme::helper` | first two (`TrailingReturnForm`: it has one) |
| `int legacy::v = ..;` | `Redecl` | refused | `acme::v` | first two |
| `void legacy::S::m(Keep) {..}` | `Redecl`, member | refused | `acme::S::m` | all three |
| `int legacy::S::k = 0;` | `Redecl`, member | refused | `acme::S::k` | first two |
| `legacy::S::In *legacy::S::f() {..}` | `Redecl`, member | refused | `acme::S::f`; the leading `legacy::S` is its own row and answers `acme::S` | unrooted |
| `struct legacy::S::In {..};` | `Redecl`, member class | refused | `acme::S::In` | no declarator forms |
| `struct legacy::Fwd {..};` | `Redecl` | refused | `acme::Fwd` | no declarator forms |
| `enum class legacy::E : int {..};` | `Redecl` | refused | `acme::E` | no declarator forms |
| `template<class T> int legacy::ft(T, Keep) {..}` | `Redecl` | refused | `acme::ft` | all three |
| `template<class T> int legacy::vt = ..;` | `Redecl` | refused | `acme::vt` | first two |
| `template<class T> void legacy::Tm<T>::m(Keep) {..}` | `Redecl`, member | refused | `acme::Tm<T>::m` | all three |
| `template<class T> int legacy::Tm<T>::k = 0;` | `Redecl`, member | refused | `acme::Tm<T>::k` | first two |
| `template<> struct legacy::Tm<int> {..};` | `SpecTarget` | refused | `acme::Tm<int>` | not a declarator (`DeclarativeRow`) |
| `template struct legacy::Tm<char>;` | `SpecTarget` | refused | `acme::Tm<char>`, `::acme::Tm<char>` | |
| `template<> int legacy::ft<int>(int, Keep) {..}` | `SpecTarget` | refused | `acme::ft<int>` | |
| `template int legacy::ft<char>(char, Keep);` | `SpecTarget` | refused | `acme::ft<char>` | |
| `friend int legacy::moving(legacy::Keep);` | `Elaborated` | refused | `acme::moving` | |
| `friend struct legacy::S;` | `Elaborated` | refused | `acme::S` | |
| `friend int legacy::ft<>(int);` | `Elaborated` | refused | `acme::ft<>` | |

Notes on the forms.

- **Member declarators.** The member is not a namespace member; its class
  is. The edit replaces the namespace components of the qualifier and
  keeps the class components, as for a class that stays. The target is the
  projected owner of the first class component
  (`projected_ref_owner` of that row). A class moves as a whole or not at
  all: a class with declarations on both sides keeps its refusal
  (`KeptClassRedeclaration`).
- **Class and enumeration definitions.** The definition attaches to the
  namespace it names, so the check requires the proposed namespace to be
  the one the written qualifier names. Under rule Q "the one it names" is
  the projected owner of the tag when the written qualifier names the
  tag's namespace. The rooted form of a class or enumeration definition,
  and of an explicit specialization of a class template, answers
  `GccPortability`, for an entity that moves as for one that stays.
- **Explicit specializations and instantiations.** A specialization
  follows its template: `owner` of a specialization is the owner of the
  primary template (WP-4735), and a specialization declared on the other
  side makes the template's owner undefined. An explicit instantiation at
  global scope of a template that stays is as written (WP-5162, section 4);
  of a template that moves it is this table's row.
- **Friends.** A qualified friend declaration names an entity declared
  before; it is a row to respell and never an owning declaration. The
  member-declarator form of a friend (`friend void legacy::S::m();`) keeps
  its refusal in a split session (`FriendMemberDeclarator`); see 9.1.
- **Unqualified declarations.** A redeclaration inside an opening has no
  qualifier and moves with its segment; `[dcl.link]` declarations
  (`extern "C"`) keep their own rule. Neither is a subject of rule Q.

## 4. Names in the definition

### 4.1 Where a name is looked up

For `int acme::moving(Keep k, Mv m) { return keep() + helper(); }`, written
at global scope:

| position | looked up from | in `P` |
|---|---|---|
| decl-specifiers, leading return type, template-head | the site | the lexical namespace (unchanged) |
| the declarator's own qualifier | the site | the lexical namespace (unchanged) |
| parameter list, trailing return type, exception specification, default arguments | the namespace the declarator names, then outward | `owner(m(d))`, then its enclosing namespaces |
| initializer of a variable, base clause and members of a class | the same | the same |
| body, and everything nested in it | block and class scopes, then the same | the same |

The first two rows are today's behaviour and stay. The last three are rule
Q. Clang agrees on each position: an unqualified `Keep` in the parameter
list, in an array bound of a parameter, in a default argument, in the
exception specification, in a trailing return type, in a variable's
initializer, in a member's declaration in an out-of-line class and in a
body is "unknown type name" or "use of undeclared identifier" once the
declarator names `acme`, and a default argument that the definition adds
is evaluated in `acme`.

### 4.2 Three outcomes

The rows of a definition that follows its entity are asked like the rows
of a moved segment, because for lookup that is what they are:

1. **As written certifies.** The name finds the same entity from `acme`
   outward: a sibling that moves with it (`Mv`, `helper`), a name from an
   enclosing namespace that nothing hides, a name that a using-directive of
   the edited unit still brings in (section 6.4), a local or a class
   member.
2. **As written refuses, the projected spelling certifies.** The name is a
   member that stays: `Keep` answers `QualifierUnstable` as written and
   `legacy::Keep` (and `::legacy::Keep`) projected. The client writes it.
3. **Neither certifies.** The row refuses with its own reason
   (`QualifierUnstable`, `DependentName`, `InsideMacroInvocation`,
   `NoEvidence`, ...). This row is the named site: the definition cannot be
   edited, so the entity cannot move with this plan. The client keeps the
   entity's segment retained (then the definition is untouched, section 5)
   or reports the row.

Prototype, for `int legacy::moving(Keep k, Mv m) { Keep a; Mv b; return
keep() + helper(); }` with `Keep`, `keep` staying and `Mv`, `helper`
moving: both `Keep` rows and `keep` refuse as written and certify
`legacy::`; both `Mv` rows and `helper` certify as written. Clang compiles
the edit (`int acme::moving(legacy::Keep k, Mv m) { legacy::Keep a; Mv b;
return legacy::keep() + helper(); }`) and rejects the unedited body.

### 4.3 Why every row is asked as written

A name that the edited program can still resolve may resolve to something
else:

```cpp
int keep() { return 40; }                    // global
namespace legacy { int keep() { return 1; } int moving(); }
int legacy::moving() { return keep(); }      // legacy::keep
```

With `moving` in `acme` and `keep` staying, `int acme::moving() { return
keep(); }` compiles and returns 40 instead of 1 (clang 19 and 22). A type
in the parameter list with the same shape, a global `Keep` behind
`legacy::Keep`, changes the function's type: clang reports "out-of-line
definition of 'moving' does not match any declaration in namespace 'acme'".
The as-written query catches both, because it compares the declarations
found in `P` with the ones found in `T`. There is no category of row that
is safe to skip.

### 4.4 The contract

The certificate of a declarator row is about the declarator-id: the
spelling names the entity's namespace, the entity is declared there, the
site encloses it, and for the form queries the return type still binds.
It says nothing about the other rows of the declaration. This is the
contract the declarator queries have today ("the caller checks other names
in the declaration and body"), and the client's sweep over the rows of the
unit satisfies it without a list of followed definitions: a row whose
scope rule Q moved, and whose meaning changed, refuses as written like any
other row whose meaning the plan changed.

A client that wants the list has it from the rows: a declaration follows
its entity exactly when its declarator row has a qualifier and its
projected owner (`projected_ref_owner` of the row, or of its first class
component) is a destination namespace.

### 4.5 Block-scope declarations

A block-scope function declaration or `extern` variable declaration in a
followed definition declares a member of the definition's namespace, not
of the namespace of the site:

```cpp
namespace legacy { int user(); int le(); }
int legacy::user() { extern int le(); return le(); }   // legacy::le
```

With `user` in `acme`, `int acme::user() { extern int le(); .. }` declares
`acme::le`. If `le` moves too, that is the same entity and the body is
unchanged. If `le` stays, the edited unit declares a new function and does
not link (clang 19 and 22). Under rule Q the block-scope declaration is
attached to the namespace of its definition, so the first case has one
owner and the second is a `SplitRedeclaration` of `le`: the row refuses,
which is the named site of 4.2. The projection refuses both cases today,
conservatively (WP-4735); step 2 replaces that by the rule.

The owner that rule Q reads for the enclosing definition is computed from
its owning declarations alone. It does not consult block-scope
declarations, so two definitions that declare each other in their bodies
do not make the rule recursive.

## 5. An entity that stays

`owner(m(d))` of a definition whose entity stays is the retained part, and
that is the namespace the projection gives the definition today. Rule Q
does not change a lookup, an ownership answer or a refusal for it. In the
example, on the prototype as on the unmodified tree, `initializeDomPass`
certifies as written, its three declarator forms answer `legacy`, and its
parameter `PassRegistry` certifies as written.

A definition that stays can still need edits, for the reason any retained
text can: a name in it denotes a member that moves. `void
legacy::Keep::km(S) {..}` with `S` moving answers `QualifierUnstable` for
`S` as written and `acme::S` projected. That is existing behaviour.

## 6. Mixed sessions

### 6.1 Redeclarations in openings and outside

The owner comes from the owning declarations; the declarations written
outside follow. A function declared in a moved segment of the header,
redeclared in an opening of the source file that moves whole, and defined
with `legacy::` at global scope has one owner, `acme`; the redeclaration
in the opening is unqualified and needs no edit, and the definition's
declarator answers `acme` (prototype). The order of the declarations in
the unit does not matter beyond `[dcl.meaning]`: an owning declaration
precedes the first qualified one.

### 6.2 Owning declarations on both sides

```cpp
namespace legacy {
int both(Keep);     // retained
int both(Keep);     // moved segment
}
int legacy::both(Keep) { return mv(); }
```

`owner(both)` is undefined (`SplitRedeclaration`). The declarator refuses
with every spelling (`QualifierUnstable`), which is rule S2 of WP-5162
with placed declarations: the plan is wrong for this entity. Under rule Q
the rows inside the definition refuse too: the definition has no namespace
in `P` from which to look anything up (rule S4). The prototype answers
`NoEvidence` for them; the plan makes it `QualifierUnstable` with the
entity, so the client sees one cause (step 4).

### 6.3 Other translation units

A session is one unit. The header's segments are the plan for every unit
that includes it, so the owner of a header-declared entity is the same in
each, and the unit that holds the qualified definition answers its
declarator from them: this is the example, where the cut is in `h.h` and
the definition in `dom.cpp`. A unit that adds an owning declaration of its
own (an opening of `legacy` in the source file that redeclares the entity
and that the plan retains) has 6.2 in that unit only, and refuses there.

The unit that holds the definition needs no opening of its own and no
input beyond the header's plan (2.3).

### 6.4 Using-directives

A using-directive does not change which entity a qualified declarator
names, and `using namespace legacy; int moving() {..}` declares
`::moving`, not a member of `legacy`. Two effects are real, and both are
existing rules:

- Names in a followed definition can be found through a directive of the
  edited unit. With `using namespace legacy;` at global scope before
  `int legacy::moving(Keep k) { return keep() + mv() + k.x; }`, the edited
  definition looks `Keep` and `keep` up in `acme`, then in the global
  namespace, where the directive (which keeps nominating the retained
  part, rule K-2 of WP-5160) makes them visible. They certify as written
  (prototype), and clang compiles the edited unit.
- A declarator whose qualifier is found through a directive can stay as
  written (the `vfs::f` case of 2.4), when the directives of the edited
  unit, including the added and respelled ones, make it name the entity's
  projected namespace.

### 6.5 Namespace aliases

`namespace L = legacy; int L::moving(Keep) {..}`. An alias of a divided
namespace keeps denoting the retained part (rule K-2; rule A of WP-5164
for the root). As written the declarator names the retained part, where
`moving` is no longer declared; clang says "does not match any declaration
in namespace 'legacy'". The row refuses as written and certifies
`acme::moving` (prototype; the edit replaces the alias component). The
session does not look for another alias that happens to name the
destination; a caller that wants one proposes it under rule W of WP-5164.

### 6.6 Namespaces below the root

A member of a namespace below the root follows that namespace:
`int legacy::sub::deep(Keep) {..}` with `sub` in a moved segment answers
`acme::sub::deep` (prototype). A nested namespace that the plan divides
between both sides is a divided namespace like the root, and its members
have the owner of their own segments. The site rule of 2.5 is the only
thing that distinguishes a definition written inside the root.

### 6.7 An entity declared only by friends

```cpp
namespace legacy { struct A { friend int f(A); }; }   // A moves
int legacy::f(A) { return 1; }
```

`f` is a member of the namespace of `A` (`[namespace.memdef]`), its only
ordinary declaration is written outside, and so it has no owning
declaration in the sense of 2.1. The projected owner refuses such an
entity today (`NoEvidence`), whether `A` moves or stays. The design adds
the missing case in two parts.

- **Owner.** When every declaration of an entity written in its namespace
  is an unqualified friend declaration, the entity is owned by the lexical
  namespace of those friends, if they agree. With that, the definition has
  a namespace in `P`: in the prototype its parameter `A` certifies as
  written and a retained `Keep` in it answers `legacy::Keep` when `A`
  moves, and a moved `mv()` in its body answers `acme::mv` when `A` stays.
- **Declarator.** The declarator row still answers `NoEvidence` in the
  prototype, as written when `A` stays and respelled when `A` moves, so
  the refusal does not come from rule Q. The declarative check needs an
  earlier declaration of the entity in the named namespace. Ordinary
  lookup does not find a function that only a friend declares, and the
  check has to accept that friend declaration as the one `[dcl.meaning]`
  requires. Step 2 confirms that this is the cause and makes the change.
  Clang 19 and 22 accept `int acme::f(A)` in the edited unit.

## 7. Composition

### 7.1 WP-5164: the nested root

WP-5164 makes the root of the projection a parameter (rule R): the
destination of a root `R` with enclosing namespace `E` is a new member
`E::n`. Its section 7.4 gives the declarator-ids of moved members written
outside the root openings to the in-place family and adds a `root` form to
each of the three queries (plan step 6), and its open question 6 asks
whether the split session should answer them instead.

**Decision: the split session answers them, by rule Q.** Rule Q is stated
on the namespaces of `P` and on `owner`; neither mentions the depth of the
root. With rule R:

- `int outer::legacy::f16() {}` at global scope: the declarator row's
  projected owner is `outer::acme`, and `respell_admissible_projected`
  certifies `outer::acme::f16`;
- `int legacy::f17() {}` inside `outer`: the full path certifies the same
  way, and the short form `acme::f17` is a caller-proposed spelling under
  rule W. `respell_admissible_written` therefore accepts declarator rows
  (`Redecl`, `SpecTarget`, friend `Elaborated`): the proposal goes through
  the declarative check of 2.4 with the proposed components resolved at
  the site;
- the site rule of 2.5 is the one WP-5164 states.

**Step 6 of WP-5164 becomes:**

> 6. **Declarator-ids outside the root openings.** No change to the
>    in-place declarator queries, `selected_openings`,
>    `NamespaceDefinition`, `verify_owner_path`, `verify_fresh_root` or
>    `OpeningLookup`. The declarator rows of a nested-root session are
>    answered by rule Q of WP-5168. This step adds the declarator roles to
>    `respell_admissible_written` and the nested-root rows of the WP-5168
>    matrix. It depends on WP-5168 steps 1 to 3 and on step 3 of this plan.

Section 7.4 of WP-5164 keeps its statement of the problem and its site
argument; its decision paragraph and the sentence "Until it lands ... the
`Redecl` row refuses" are replaced by a reference to rule Q. Its finding
10.2.2 (the in-place queries resolve a nested opening to its outermost
opening) stays a documented property of the frozen family.

### 7.2 The in-place declarator family

The three `*_in_place` queries answer, for a session without a plan, a
set of renamed openings and a new root name, the question that a split
session with those openings moved whole answers for the same row, plus one
unit-wide promise of their own (`verify_retained_use_sites`). They are the second
projection that decision 9 of WP-5162 rules out for new work.

**Decision.** They get no new capability: no root, no segments, no
templates. A client with a split session uses the session. In a step of
its own they become views:

- validate the openings and the new name as today (these are the checks
  `with_retained_openings` runs);
- build, once per `(root, openings, new name)` and cached on the session
  like the retained-use memo, the split session that moves those openings
  whole, without added directives;
- answer the declarator through `respell_admissible`, or the form query,
  on that session with the row's projected owner as the target, in the
  rooted spelling the family promises;
- keep `verify_retained_use_sites` as the family's additional condition.

`OpeningLookup`, `NamespaceDefinition`, `verify_owner_path` and
`verify_fresh_root` are then deleted. The gate is the family's existing
suite, unchanged: a view that answers differently on any of its cases is a
finding about one of the two projections and is resolved before the
deletion. Until that step the family stays as it is, and its refusal of a
split session stays.

### 7.3 WP-5162: rules E, D and S

- **Rule E** (a declaration that writes no text needs no placement) and
  rule Q are about disjoint declarations: a declaration written outside
  writes text, in no opening. Neither needs a placement, for different
  reasons. They meet at the members an explicit instantiation
  instantiates: rule E lists them in the namespace of their pattern, and
  the pattern's namespace in `P` is the owner of the template, the same
  namespace rule Q gives the instantiation's declarator.
- **Rule D** (unplaced members). An unplaced owning declaration leaves
  `owner` undefined. Nothing is added: rule Q reads `owner`.
- **Rule S2.** Every row that denotes an entity without an owner refuses.
  The declarator row of a definition written outside is such a row.
- **Rule S4.** "A row written inside an unplaced declaration has no scope
  in `P`." Rule Q adds one way to have no scope: a row inside a declaration
  written outside whose entity has no owner (6.2). The refusal is per row.
- **Finding 7.2.2 of WP-5162** (an out-of-class member definition, explicit
  specialization or explicit instantiation of a template that moves, in
  file text outside every opening, refuses as written and for every
  respelling) is this package and is closed by it. Its finding 7.2.1
  (`SplitRedeclaration` does not name the declaration on the other side)
  is the refusal of 6.2 and applies unchanged.
- **Argument-dependent calls as written** (WP-5162, section 3) need
  nothing: the candidate comparison runs from the scope of the call, which
  rule Q supplies.

### 7.4 WP-5160: rule K-2

A using-directive or alias that names a divided namespace denotes its
retained part. Rule Q relies on it in 2.4 (the as-written declarator names
the retained part and so refuses), 6.4 and 6.5, and adds nothing to it.
The directives that `respelled_directives()` lists and the added
directives of the plan are edges of `P` like any other and are walked by
the lookups of a followed definition from their positions.

## 8. Plan

### 8.1 Steps

1. **Rule Q in the projection (`kiln_ast`).**
   `OpeningSplit::entity_site_scope`: for a declaration whose lexical
   namespace does not project from its semantic namespace, the projected
   owner of its namespace member; applied where the split resolves the
   scope of an edit site (`resolve_edit_scope`). The walk to the namespace
   member follows semantic contexts, the closure owner of a lambda and the
   function of a block-scope declaration. The owner is computed from the
   owning declarations and memoized per member in the split, so that a
   lookup in a body costs one map lookup after the first.
2. **Ownership.** Remove the destination refusal in
   `declarative_ownership_at`. In `projected_entity_owner`: the
   friends-only owner (6.7), and in the declarative check an earlier
   friend declaration of the entity counts as its earlier declaration. A
   block-scope `extern` declaration inside a declaration written outside
   is attached to the namespace rule Q gives that declaration, which
   replaces the conservative refusal the spec records for it (a
   block-scope `extern` that then disagrees with its entity's owner is a
   `SplitRedeclaration`, as for one written in an opening).
3. **Driver (`kiln_driver`).** `check_member_class_placement`: a class
   whose every declaration is carried gives its out-of-line members the
   class's projected owner. `check_tag_definition_namespace`: the written
   namespace is read through the tag's projected owner. `scope_set`: the
   nominated scope of a declarator frame is always handed to the projection
   as a declaration of the frame (the row's `enclosing`, or the frame's
   declarator when `enclosing` does not reach the nominated scope), never
   as the bare namespace, in a split session; a frame that has neither
   refuses `NoEvidence` when its nominated namespace is divided.
4. **Refusal reasons.** A scope that fails because the member's owner is
   undefined maps to `QualifierUnstable` for the rows inside the
   declaration (today the edit-scope error is flattened to `NoEvidence`),
   and carries the declaration on the other side once finding 7.2.1 of
   WP-5162 is implemented.
5. **Tests** (8.2) for the baselines 19 and 22, with the changed
   expectation of the existing suite.
6. **Spec and API documentation** (8.3).
7. **Nested root** (after WP-5164 steps 1 to 3): declarator roles in
   `respell_admissible_written`; the nested rows of the matrix. This is
   step 6 of WP-5164 as rewritten in 7.1.
8. **The in-place family as views** (7.2), then the deletion of
   `OpeningLookup`.

The prototype has step 1 without the memo, the removal and the
friends-only owner of step 2, and the class and tag changes of step 3. It
does not have the walk through a closure owner (a local class follows its
function; the rows of a lambda in the initializer of a followed variable
refuse `NoEvidence`), the block-scope attachment, the friend case of the
declarative check, the `scope_set` hand-off (no row of the matrix reached
the bare namespace) or step 4.

Steps 1 to 4 are one change: step 1 without step 2 answers the names of a
definition for an edit whose declarator still refuses, and step 2 without
step 1 certifies a declarator whose definition is judged from the wrong
namespace. Steps 7 and 8 are
independent of each other.

### 8.2 Test matrix

Each case is a pair of header and source with a plan, run for 19 and 22;
each certified edit is applied and compiled by clang 19 and 22; each
refused twin states the clang diagnostic of the unedited or wrongly edited
unit.

| group | certified | refused twin |
|---|---|---|
| the example | `acme::moving`, three forms; `initializeDomPass` and its parameter as written; the call in `main` projected | `legacy::moving` as written ("does not match any declaration in namespace 'legacy'") |
| names of a function | parameter, body and local `Keep` projected; `Mv`, `helper` as written; trailing return | as written `Keep` ("unknown type name"); the hidden global `keep` (returns 40) and the hidden global `Keep` ("does not match any declaration in namespace 'acme'") |
| positions | array bound of a parameter, default argument, exception specification, trailing return type, leading return type (lexical, as written), a redeclaration that is not a definition | each as written |
| variable | declarator, initializer rows; lambda and local class in the initializer and body | as written initializer name ("use of undeclared identifier") |
| members of a moving class | member function, static data member, member class, member with a leading return type naming the class; members of a staying class that name the moving one | class with declarations on both sides (`KeptClassRedeclaration`); as written `Keep` |
| tags | class definition, enumeration definition; a tag that stays as written | rooted definition (`GccPortability`) |
| templates | function template, variable template, members of a class template, explicit specializations and instantiations of class, function and variable templates; an instantiation of a template that stays, as written | a specialization on the other side of its template (`QualifierUnstable`) |
| friends | qualified friend function, class, template specialization; entity declared only by friends, moving and staying (names in the definition, and the declarator after step 2) | member-declarator friend (`FriendMemberDeclarator`) |
| mixed | redeclared in an opening and defined outside; a member of a moved nested namespace; alias-spelled declarator; names found through a using-directive; declarator found through a using-directive | owning declarations on both sides (declarator and inner rows); definition inside the retained part for a moved nested member ("does not enclose"); the mirror case |
| inline namespaces | a member of an inline namespace below the root, spelled through the inline namespace and through its parent | the spellings the retained case refuses (`GccPortability`), unchanged |
| block-scope `extern` | function and the entity of its block-scope declaration both move | function moves, the entity stays (the edited unit does not link) |
| nested root (step 7) | `outer::acme::f16`; `acme::f17` by rule W | the proposal `legacy::f17` |
| in-place views (step 8) | the family's existing suite, unchanged | |

One expectation of the existing suites changes:
`vfs_whole_opening_regressions_and_edited_openings_completeness` pinned
`QualifierUnstable` for the declarator `vfs::f` as written with every
opening of `legacy` moved. Under rule Q it certifies as written (2.4);
clang accepts the edited unit. Everything else in the requalification
suites passes on the prototype unchanged.

### 8.3 Spec text

In `spec/ast.md`:

**"Retained openings after a namespace split (WP-4697)".** Replace "The
projected lexical namespace must still enclose the declarator's owner, and
an earlier owning declaration must remain in the retained namespace
([namespace.memdef]/2, [dcl.meaning])" by:

> The projected lexical namespace must still enclose the declarator's
> owner, and an earlier declaration of the entity must be a member of the
> namespace the spelling names in the projection, the retained namespace or
> a destination ([namespace.memdef]/2, [dcl.meaning]; WP-5168).

and "use this projected lookup for a retained declaration" by "use this
projected lookup for every declaration".

**New section "Declarations written outside their namespace (WP-5168)"**,
after "Projected semantic namespace ownership (WP-4735)":

> A declaration is *written outside* when its lexical namespace in the
> projection does not project from its semantic namespace: a declaration
> with a qualified declarator-id, class-head-name or specialization target
> that is not written in its own namespace, and every declaration inside
> one. Its *namespace member* is the declaration itself, or the outermost
> class, function or variable containing it that is a namespace member (a
> lambda through its closure owner, a block-scope declaration through its
> function).
>
> In a split session (`with_retained_openings`, `with_split_segments`) the
> namespace of a declaration written outside is the projected owner of its
> namespace member. Lookups that start in the declaration (names at or
> after the declarator-id, the initializer, the base clause, the member
> specification, the body and everything nested in them) start in that
> namespace. Names before the declarator-id, including its
> nested-name-specifier, are looked up in the lexical namespace of the
> site. When the projected owner is undefined (`SplitRedeclaration`, an
> unplaced owning declaration) every such lookup refuses with
> `QualifierUnstable`.
>
> A plan carries no placement for a declaration written outside. Its
> declarator-id, class-head-name, specialization target or friend name is
> certified by `respell_admissible`, `respell_admissible_projected` and the
> declarator form queries: the spelling must name, in the projection, a
> namespace that holds an earlier declaration of the entity and that the
> lexical namespace of the site encloses. A member declarator replaces the
> namespace components of its qualifier with the projected owner of its
> first class component; a class whose every declaration is carried takes
> its out-of-line members along. The certificate covers the declarator-id.
> The other names of the declaration are certified separately, as written
> or respelled, like the names of a moved segment.
>
> A declaration written outside whose entity stays has the retained
> namespace as before.

**"Projected semantic namespace ownership (WP-4735)".** In the list
"Ownership projection fails closed":

- add: "An entity whose only declarations written in its namespace are
  unqualified friend declarations is owned by the lexical namespace of
  those friends when they agree (`[namespace.memdef]/3`); a qualified
  declaration written elsewhere does not make it unanswerable (WP-5168)."
- replace the sentence that begins "However, in split sessions ... a
  block-scope `extern` inside an out-of-line qualified definition written
  in a different lexical namespace ... is conservatively refused" by: "In
  split sessions a block-scope `extern` inside a declaration written
  outside is attached to the projected owner of that declaration's
  namespace member (WP-5168); it refuses with `QualifierUnstable`
  (`NsViewError::SplitRedeclaration`) when that is not the owner of its
  entity."

**API documentation.** `RequalSession::with_split_segments` and
`with_retained_openings`: "Declarations written outside the openings are
not part of the plan; they follow their entity." The declarator form
queries: the target of a moved member is a destination namespace. The
`*_in_place` queries: "For a split session, ask the session."

## 9. Limits and findings

### 9.1 Limits of this design

1. **Friend member declarators.** `friend void legacy::S::m();` naming a
   member of a moving class keeps `FriendMemberDeclarator` in a split
   session. The rule covers it (the class row's projected owner); the
   refusal is older than this design and is lifted separately.
2. **Names after the declarator-id of a qualified friend.** The standard
   searches the nominated namespace first for an unqualified name in the
   declarator of `friend int legacy::moving(Keep);`. Clang 19 and 22 do not
   (they reject that declaration, "unknown type name 'Keep'"), so text that
   both compilers accept qualifies those names already. The session answers
   `NoEvidence` for such a row, before and after this design.
3. **The rooted form of a class or enumeration definition** or of a class
   template specialization stays `GccPortability`.
4. **A definition inside the root on the wrong side** is refused, not
   repaired. The repair is a plan decision (2.5).
5. **No aggregate query.** The session does not certify "this definition,
   whole". The row queries are the contract (4.4); see open question 2.
6. **Text does not move.** A client that also wants the definition's text
   inside a destination opening moves it with a plan of placements, which
   is a different session.

### 9.2 Findings outside this design

1. A cut location in a header that is given as a location of the file's
   buffer, not of the inclusion that the unit lexed, refuses the session
   with `UnsupportedForm` naming the boundary, with no hint that the
   location is in the wrong space. `with_placements` canonicalizes such
   locations; `with_split_segments` does not.
2. The spec sentence "an earlier owning declaration must remain in the
   retained namespace" and the test that pinned `QualifierUnstable` for
   `vfs::f` described the missing half of the ownership rule as a
   requirement. Both are corrected by this design.
3. For `friend int legacy::moving(Keep);` in a class at global scope, with
   `Keep` a member of `legacy`, kiln accepts the declaration under the
   baselines 19 and 22 and both clangs reject it. Kiln follows the
   standard's rule here; whether the baselines should reproduce the
   compilers' behaviour is a question for the dialect table, not for the
   requalification API.
4. A function declared only by a friend and defined with a qualified
   declarator-id (6.7) answers `NoEvidence` for its declarator in a split
   session when nothing about it moves: the projected owner is
   unanswerable, and with the owner defined the declarator still refuses.
   Step 2 closes both.
5. Rows inside a declaration whose scope cannot be resolved report
   `NoEvidence` whatever the cause, because the edit-scope error is
   flattened where it is mapped to a reason. Step 4 fixes the case this
   design introduces; the mapping is shared by other paths.

## 10. Open questions

1. **Timing of step 8.** The in-place family can stay a second projection
   for as long as its suite is the only client. Is there a consumer of the
   `*_in_place` queries that cannot build a split session? If not, step 8
   can follow steps 1 to 4 directly.
2. **An aggregate query.** Should the session offer
   `respell_definition_projected(row)`, defined as the composition of the
   row queries over the declaration (the declarator's edit, the list of
   rows to respell, or the first row with no certified spelling)? It adds
   no lookup and no rule; it would save downstream refactoring tooling a
   sweep it already runs for moved segments.
3. **A second alias.** In 6.5 the session answers the path of the
   destination. If the unit has `namespace A = acme;`-like aliases after
   the edit (added by the client), should the projected spelling prefer
   one? The design says no: rule W is the place for caller-chosen
   spellings.
4. **Definition inside the root, wrong side.** Should the session report
   the segment that has to change sides (it knows the declaration and its
   entity's owner), in the shape of the unplaced-member list of WP-5162?
