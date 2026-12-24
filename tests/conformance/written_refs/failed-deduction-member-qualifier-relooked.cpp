// A failed deduction whose member access finds the first name of its
// qualifier in the object's class, as something else than the definition
// found ([basic.lookup.qual.general]/2-3): the key has a row for the
// component, which the definition resolved, so it is not in the key's region
// (spec/ast.md §18.9.1, §18.14.11).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-member-qualifier-relooked.refs

template <class T> T dv() noexcept;
struct A { int size; void f(int); template <class U> void g(); };
struct Z { int size; void f(int); template <class U> void g(); };
namespace N { struct B { int size; }; }

// The access fails after the lookup: `Z` is no base of `S`.
struct S : A { using A = Z; };
struct SN : N::B { struct N { using B = Z; }; };
struct ToS { S *operator->(); using A = Z; };
template <class T> struct Ptr { T *operator->(); };

template <class T> auto ptr(int) -> decltype(dv<T *>()->A::size);
template <class T> char ptr(...);
static_assert(sizeof(ptr<S>(0)) == 1);
static_assert(sizeof(ptr<A>(0)) == sizeof(int));
template <class T> auto dot(int) -> decltype(dv<T &>().A::size);
template <class T> char dot(...);
static_assert(sizeof(dot<S>(0)) == 1);
template <class T> decltype(dv<T *>()->A::size) lead(int);
template <class T> char lead(...);
static_assert(sizeof(lead<S>(0)) == 1);
template <class T> auto arrow(int) -> decltype(dv<T &>()->A::size);
template <class T> char arrow(...);
static_assert(sizeof(arrow<ToS>(0)) == 1);
template <class T> auto wrap(int) -> decltype(dv<Ptr<T>>()->A::size);
template <class T> char wrap(...);
static_assert(sizeof(wrap<S>(0)) == 1);

// Every component behind the first.
template <class T> auto two(int) -> decltype(dv<T *>()->N::B::size);
template <class T> char two(...);
static_assert(sizeof(two<SN>(0)) == 1);

// The other member forms.
template <class T> auto call(int) -> decltype(dv<T *>()->A::f(1), 1);
template <class T> char call(...);
static_assert(sizeof(call<S>(0)) == 1);
template <class T> auto tmpl(int) -> decltype(dv<T *>()->A::template g<int>(), 1);
template <class T> char tmpl(...);
static_assert(sizeof(tmpl<S>(0)) == 1);
template <class T> auto dtor(int) -> decltype(dv<T *>()->N::B::~B(), 1);
template <class T> char dtor(...);
static_assert(sizeof(dtor<SN>(0)) == 1);

// In a parameter type and a default argument.
template <class T> int param(decltype(dv<T *>()->A::size) *);
template <class T> char param(...);
static_assert(sizeof(param<S>(nullptr)) == 1);
template <class T, class = decltype(dv<T *>()->A::size)> int dflt(int);
template <class T> char dflt(...);
static_assert(sizeof(dflt<S>(0)) == 1);
