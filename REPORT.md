# WP-5595, step 1: `this->AL::m()` bound to another function than at the definition

Base: main 301d44dbb, x86_64. No code is committed. Two throwaway changes were built to test cause and fix; both are reverted.

## Answers

1. **Cause (confirmed by throwaway changes).** Nothing stores that the definition already bound the qualifier. At instantiation kiln tries to work it out again from the types, and that test only recognises members of a PRIMARY class template. Three separate conditions fail, one per shape. See "Cause".
2. **Extent.** Only `this->` and `c->` are wrong in the big matrix. `(*this).` and a reference to the class's own name are right. A written-out type (`C<T*>&`) is wrong with `.` too.
   The overload-set form `this->AL::o(t)` and `this->AL::template f<T>()` are wrong in the same shapes, also with a written base.
   With a class name as qualifier (`this->Base::o(t)`) kiln does not call the wrong function but **rejects a valid program**.
3. **`k->AL::m()` on an explicitly specialized member class: the standard says 2.** clang 19 and 22 are right; g++ and kiln (1) are wrong. This is WP-5792's lookup; nothing extra is needed here.
4. **Item 1 itself goes the other way.** By the letter of the standard `this->AL::m()` would also be 2 (the name is dependent, [temp.dep.type]/5.4). clang 19 / 22 and g++ 13 / 14 / 16.1 all give 1, and so does kiln in the primary template. The fix follows the five compilers against the text. This needs a ruling and a sentence in the spec.
5. **Proposed fix (B):** store at the definition that the binding stands, and let the instantiation read it. One predicate, "the object's class encloses the use", decides both this package and WP-5792.

## The program of the brief

```
extern "C" int printf(const char *, ...);
struct Base { int m() { return 1; } }; using AL = Base; struct OB { int m() { return 2; } };
struct Rd { using AL = OB; }; struct Val : Base, OB, Rd {};
template<class T> struct C; template<class T> struct C<T*> : T { int f() { return this->AL::m(); } };
template<class T> struct O { template<class U> struct N : T { int f() { return this->AL::m(); } }; };
template<class T> struct F : T { friend int fr(F* c) { return c->AL::m(); } };
template<class T> struct Q { struct K : Base {}; int g(K* k) { return k->AL::m(); } };
template<> struct Q<int>::K : Base, OB, Rd {};
template<class T> struct P : T { int f() { return this->AL::m(); } };
int main() { F<Val> fv; Q<int>::K k; printf("%d %d %d %d | %d\n", C<Val*>().f(), O<Val>::N<int>().f(), fr(&fv), Q<int>().g(&k), P<Val>().f()); }
```
| | partial spec. | member class template | friend | `k->` explicit spec. | primary |
|---|---|---|---|---|---|
| clang 19, clang 22 | 1 | 1 | 1 | 2 | 1 |
| g++ 13, 14, 16.1 | 1 | 1 | 1 | 1 | 1 |
| kiln, levels 19 and 22 | **2** | **2** | **2** | 1 | 1 |

## Cause

All in `crates/kiln_sema/src`.
- At the definition `Sema::begin_member_qualifier` (templ/actions.rs) knows the answer: the object's class is the current instantiation (`MemberScope::Class`) or not (`MemberScope::Dependent`). This is not kept in the expression.
- At instantiation `subst_dependent_scope_member_expr` (templ/subst/exprs.rs:2150) guesses it again with `pattern_object_dependent` (:3177) and `relook_applies` (:3213). If the guess is "not bound", `relook_member_root` (:3243) looks the first name up in the class of the object, and that name replaces the definition's.
- For `this->` and `c->` the object has gone through a pointer conversion, and its type reads as `C<T*>` instead of the class's own name. (Reading; it is why `(*this).` and `r.` are right.) Then three conditions must hold for "bound", and each shape fails one:

| shape | condition that fails | confirmed by relaxing only that condition: result for (partial, member template, friend) |
|---|---|---|
| partial specialization | `names_own_args` (templ/actions.rs:793) compares with the primary's parameters only | 1 2 2 |
| member class template | the substituted class's template must be the pattern's own template; for a member template it is the member of the instantiated outer class | 2 1 2 |
| friend defined in the class | `encloses` follows the semantic context; a friend's is the namespace | 2 2 1 |

All three relaxed: 1 1 1.

## Matrix

A script generated 5840 cells per compiler at C++20: 22 shapes x base only through `T` or also written x 5 qualifiers (alias, class name, namespace, template-id, `template` keyword) x `T` hides the name or not x object (`this->`, `(*this).`, `c->`, `r.`) x form (`m()`, `o(t)` overload set, `f<T>()`, destructor).
Shapes: primary, partial specialization, member class template (base `T` of its own or of the outer template), friends of these three, explicitly specialized member, nested class, local class, lambda, generic lambda (also in a partial specialization), member template, members defined out of class, default member initializers, and four shapes whose object's class does NOT enclose the use.

kiln main against clang, member functions (not destructors), class encloses the use, same at both levels:
| shapes | form | clang 19 / 22 | g++ 13 / 14 / 16.1 | kiln main |
|---|---|---|---|---|
| partial specialization (in class, out of class, generic lambda, default member initializer); member class template; friend of primary, partial specialization and member class template | `m()`, `o(t)`, base only through `T` | 1 | 1 | 2 |
| same | `f<T>()`, base only through `T` | 1 | rejected | 2 |
| same | `o(t)`, `f<T>()`, written base, qualifier alias or namespace | 1 | 1 | 2 |
| same | `o(t)`, `f<T>()`, written base, qualifier is the class name | 1 | 1 | **rejected** |
| same | `m()`, written base (resolved at the definition) | 1 | 1 | 1 |
| all others whose class encloses the use | all three | same as kiln | | right |

All wrong rows have `T` hiding the name and an arrow. Without hiding there is no difference.
The rejected program, reduced:
```
struct Base { template<class U> int o(U*) { return 1; } int o(int) { return 1; } };
struct Other { template<class U> int o(U*) { return 2; } int o(int) { return 2; } };
struct Val { struct Base : Other { }; };
template<class T> struct C;
template<class T> struct C<T*> : T, Base { int f() { return this->Base::o((T*)0); } };
int main() { return C<Val*>().f(); }
```
clang 19 / 22, g++ 13 / 14 / 16.1: accepted, 1. kiln at both levels: "member 'Base' found in multiple base classes of different types".

C++17 and C++23: all 5840 cells equal the C++20 ones, for all five compilers and kiln.

73 more programs, one per question (written-out object types, enclosing classes, other specializations, operands, names found only in `T`). kiln main, and with each fix; g++ 13 / 14 / 16.1 give 1 in every row shown (g++ 13 rejects the `this auto&` program):
| object / place | clang 19, 22 | main | fix A | fix B |
|---|---|---|---|---|
| partial spec., written `C<T*>*`, `C<T*>&` | 1 | 2 | 1 | 1 |
| friend, written `C<T>*`, `C<T>&` | 1 | 2 | 1 | 1 |
| member class template, `N<U>*`, `typename O<T>::template N<U>*` | 1 | 2 | 1 | 1 |
| nested class, or local class in a member, of a partial spec., object of the enclosing class | 1 | 2 | 1 | 1 |
| static member function; `static_cast<C*>(p)->`; constructor initializer; out-of-class member of a member class template | 1 | 2 | 1 | 1 |
| partial spec. of a member class template (3 variants); constant argument `C<T, 0>`; two and three template levels | 1 | 2 | 1 | 1 |
| `decltype`, `noexcept`, requires-clause operands in a partial spec. / member class template | 1 | 2 | 1 | 1 |
| generic lambda in a friend; friend in a nested class with the enclosing object | 1 | 2 | 1 | 1 |
| **friend function TEMPLATE** (primary, partial spec.) | 1 | 2 | **2** | 1 |
| **`C<T, Ts...>`** partial spec. | 1 | 2 | **2** | 1 |
| must stay looked up again (g++: 1): another specialization (`C<T*>*` in `C<T>`, `C<T>*` in `C<T*>`, `C<T,int>*` in `C<T,char>`), `C<U>*` in a member template with `U` = `T`, function templates, `auto* w = this`, deducing `this auto&` | 2 | 2 | 2 | 2 |

## `k->AL::m()`, member class specialized explicitly: the standard

Working draft:
- [basic.lookup.qual.general]/2: "The lookup context of a member-qualified name is the type of its associated object expression (considered dependent if the object expression is type-dependent)."
- /3: "Unless otherwise specified, a qualified name undergoes qualified name lookup in its lookup context from the point where it appears unless the lookup context either is dependent and is not the current instantiation ([temp.dep.type]) or is not a class or class template. If nothing is found by qualified lookup for a member-qualified name that is the terminal name of a nested-name-specifier and is not dependent, it undergoes unqualified lookup. [Note 2: During lookup for a template specialization, no names are dependent.]"
- [temp.dep.type]/10.3: a type is dependent if it is "a nested class or enumeration that is a direct member of a class that is the current instantiation".
- /5.2: a qualified name is dependent if "its lookup context is dependent and is not the current instantiation".

In `Q<T>::g`, `K` is such a nested class and does not enclose the use, so it is dependent and not the current instantiation. `AL` is dependent, and is looked up in `Q<int>::K` at instantiation. That finds `Rd::AL` = `OB`: **2**.
C++20 gives the same order ([basic.lookup.classref]/4): "first looked up in the class of the object expression and the name, if found, is used. Otherwise it is looked up in the context of the entire postfix-expression."

For item 1 the same text also gives 2. The object is the current instantiation, but /5.4 makes the name dependent when the "lookup context is the current instantiation and has at least one dependent base class, and qualified name lookup for the name finds nothing". No compiler tested does this.

Core issues (list revision 121, 2026-10-10):
- CWG2926 (drafting): the proposed text says that for a dependent context that is not the current instantiation "the lookup is done from the point of instantiation". This supports 2 for `k->`.
- CWG2920 (open): `this->BaseT<T>::Foo()` in a class with a dependent base. Same place, but about needing the keyword `template`.
- CWG1619 (open): "current instantiation" is not defined precisely.
- CWG1835 (resolved): member lookup before `<`.
- A text search of the active, defect and closed lists found no issue about item 1's difference between text and compilers.

## The rule, and the neighbour package

> At the instantiation the definition's binding of the first name stands if the object's class is not declared in a template, or if it lexically encloses the use (a friend function defined in the class counts as inside). Otherwise the first name is looked up in the object's class, and the definition's binding is used only if nothing is found.

- WP-5792 is the "otherwise" for classes that do not enclose the use and today are never looked up again. It owns the lookup.
- This package is the first half: classes that do enclose the use and today are looked up again by mistake.
- So this package adds no lookup. It supplies the test that WP-5792's lookup is called behind.
- This is about what kiln compiles. The rule for written-reference routes is narrower (no dependent base) and does not change.

## Proposed fix

**B (recommended): store the answer.** `begin_member_qualifier` evaluates the predicate. A flag goes on `CXXDependentScopeMemberExpr` in a free flag bit. Instantiation reads it, and copies it when the access stays dependent after a partial substitution. `PatternObject`, `pattern_object_dependent` and `relook_applies` disappear.
- `current_instantiation` must follow the lexical context too (friends).
- Carrier (proposal, not built): a field in `Qualifier`, which already goes from the parser through all sites that build such an access with a qualifier.
- Tested with a throwaway version (the answer kept in memory only, so no file round trip): 420 cells (210 per level) of the matrix change, all to clang's answer, none away from it; the same at C++17 and C++23. No difference from clang is left where the class encloses the use, except the destructor forms below. The small programs are right too, the friend function template and `C<T, Ts...>` included.
- The class-name rejection disappears as well, since the second lookup is no longer made.

**A (alternative): repair the guess at instantiation** by relaxing the three conditions. No stored fact. The matrix changes in the same 420 cells as with B. It leaves the friend function template and `C<T, Ts...>` wrong; each needs one more special case, not tried.

Risks of B:
- The flag changes what a stored expression means. An older header snapshot or module file lacks it, and would be read as "look up again" also in primary templates. So both formats need a step. **I need the numbers.**
- By reading, the module identity of an expression does not include the flag bits, so identities do not change. To be checked by a test.
- A site that rebuilds the access and forgets the flag brings the old error back. Tests: two template levels, generic lambdas, module and header snapshot round trips.

## Written references

On a program with all shapes, fix A and fix B change only `spec=` rows, both in the same way and the same at both levels:
```
main: 7:27-7:29  nns  'AL' -> Val::AL@4:31 spec=C<Val *>::m1@7:7
      7:31-7:32  member  'm' -> OB::m@2:17 spec=C<Val *>::m1@7:7
fix:  7:31-7:32  member  'm' -> Base::m@1:19 spec=C<Val *>::m1@7:7
```
The extra `AL` row goes away, as in the primary template today: the definition's row already names the right entity. `m`, `o` and `f` name the function that is now called. Definition rows and their missing routes are unchanged.

## Items 2 to 4 (prepared; the test and the code comment are committed, the spec text is not)

- Two pins in `wp5523_current_inst_context_rule_and_edge_pins`: a friend defined in the class (rows `AL`, `In`, `IB`), and a chain of 66 concrete classes.
- The test passes with them. Each mutant fails at its own pin: without `|| in_declarator_scope_of(c)` the friend's row is `NotInScope`; without the `DEPENDENT_CTX` guard the deep chain's row is `NotInScope`.
- The comment of part 4 of that test, the comment in `class/access.rs`, and the spec: friends named in clause (ii), the known limit of a dropped ill-formed base. The spec sentence that kiln keeps the definition's binding is true only with the fix, so it goes in with it.

## Found on the way (not part of this package)

1. **Valid programs rejected**: a first name found only in `T`, on an object of the current instantiation. Primary template too, both levels. clang 19 / 22 and g++ 13 / 14 / 16.1 accept it (2); kiln: "use of undeclared identifier 'type'".
```
struct OB { int m() { return 2; } }; struct W : OB { using type = OB; };
template<class T> struct C : T { int f() { return this->type::m(); } };
int main() { return C<W>().f(); }
```
2. **Another function than clang**: an object reached through `operator->`. clang 19 / 22: 2; g++ and kiln: 1. By [temp.dep.type]/5.2 I read 2.
```
struct Base { int m() { return 1; } }; struct OB { int m() { return 2; } }; using AL = Base;
struct Val : Base, OB { using AL = OB; };
template<class U> struct Ptr { U* p; U* operator->() { return p; } };
template<class T> struct C : T { int f() { Ptr<C> w{this}; return w->AL::m(); } };
int main() { C<Val> x; return x.f(); }
```
3. **Valid program rejected**: a friend whose return type uses the class. clang 19 / 22 and g++ 13 / 14 / 16.1 accept it; kiln at both levels: "member access into incomplete type".
```
struct Base { char z(); };
template<class T> struct C : T { friend auto f(C* c) -> decltype(c->z()) { return 1; } };
int main() { C<Base> x; return f(&x) - 1; }
```
4. **Destructor forms** `x.TB<int>::~TB()` with the base only through `T`: both clang versions reject them, kiln and g++ accept. Where the object's class does not enclose the use, `x.NS::B::~B()` with `T` hiding the name gives 2 in clang 22, a rejection in clang 19, and 1 in g++ and kiln; that is in WP-5792's scope.

## Not run

aarch64; the conformance corpus; any cargo gate except the one test above; module or header snapshot round trips; IR comparison.

## Rulings needed

1. Item 1 follows the five compilers against [temp.dep.type]/5.4, and the spec says so. Yes?
2. `k->AL::m()` becomes 2 at both levels (standard and clang), delivered by WP-5792. Yes?
3. Fix B, with one format step each for header snapshots and module images: which numbers?
4. The predicate "the object's class encloses the use" is written once, on WP-5792's branch, and this package builds on it. Or should this package bring it?
5. The four findings above: separate packages?
