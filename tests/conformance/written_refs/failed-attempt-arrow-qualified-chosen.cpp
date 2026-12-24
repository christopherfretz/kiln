// The row that failed-attempt-arrow-qualified.cpp has for a failed access
// names the `operator->` chosen for this object, and only the access that
// failed after its `->` was applied has one (spec/ast.md §18.14.12, WP-6354).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-arrow-qualified-chosen.refs

template <class T> T dv() noexcept;
struct Q { int q; };
namespace N { struct B { int size; }; template <class> struct W { int size; }; }
struct None { struct N {}; };
struct In { Q *p; int foo(int); };
struct Good : In { struct N { using B = In; }; };
struct Wrap { None *operator->(); };
struct Wrap2 { None *operator->(); };
struct WGood { Good *operator->(); };
template <class T> struct Inc { struct N { struct K {}; }; };
struct WInc { Inc<int> *operator->(); };

// The const and the non-const overload; a template beside a function.
struct Const { None *operator->(); None *operator->() const; };
struct Tmpl { template <class U = None> U *operator->(); None *operator->() const; };
struct Constrained { template <class U = None> requires (sizeof(U) > 9) U *operator->(); None *operator->() const; };
template <class T> auto obj(int) -> decltype(dv<T>()->N::B::~B(), 0);
template <class T> char obj(...);
static_assert(sizeof(obj<Const &>(0)) == 1);
static_assert(sizeof(obj<const Const &>(0)) == 1);
static_assert(sizeof(obj<Tmpl &>(0)) == 1);
static_assert(sizeof(obj<const Tmpl &>(0)) == 1);
static_assert(sizeof(obj<Constrained &>(0)) == 1); // the const one
// A deleted one is not named: (unresolved), as for `->nope`. A private one is.
struct Deleted { None *operator->() = delete; };
class Private { None *operator->(); };
static_assert(sizeof(obj<Deleted>(0)) == 1);
static_assert(sizeof(obj<Private>(0)) == 1);
// The class behind the pointer is instantiated by the `->`.
static_assert(sizeof(obj<Inc<char> *>(0)) == 1);
static_assert(sizeof(obj<WInc>(0)) == 1);

// Nested accesses. The outer `->` is never applied: only the inner one has a row.
template <class T> auto outer(int) -> decltype((dv<T>()->N::B::p)->q, 0);
template <class T> char outer(...);
static_assert(sizeof(outer<Wrap>(0)) == 1);
// `N` has no `W` in the class, so the argument of `W` is not reached.
template <class T, class U>
auto arg(int) -> decltype(dv<T>()->N::template W<decltype(dv<U>()->N::B::~B())>::size, 0);
template <class T, class U> char arg(...);
static_assert(sizeof(arg<Wrap, Wrap2>(0)) == 1);
// Without a qualifier the argument comes before the outer `->`.
template <class T, class U>
auto inner(int) -> decltype(dv<T>()->template g<decltype(dv<U>()->N::B::~B())>(), 0);
template <class T, class U> char inner(...);
static_assert(sizeof(inner<Wrap, Wrap2>(0)) == 1);
// The callee's `->` succeeds, then the argument's access fails.
template <class T, class U> auto call(int) -> decltype(dv<T>()->N::B::foo(dv<U>()->N::B::~B()), 0);
template <class T, class U> char call(...);
static_assert(sizeof(call<WGood, Wrap>(0)) == 1); // both
static_assert(sizeof(call<Wrap2, Wrap>(0)) == 1); // the callee's
// Both succeed: one row each, as before.
template <class T> auto good(int) -> decltype(dv<T>()->N::B::p->q, char());
template <class T> int good(...);
static_assert(sizeof(good<WGood>(0)) == 1);
