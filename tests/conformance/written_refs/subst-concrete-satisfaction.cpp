// WP-4483: both direct and delegated constraint checks retain their lookups.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-concrete-satisfaction.refs

struct Base0 {};
template <class T> T mk();
namespace n1 { struct A : Base0 {}; struct D : Base0 {}; int f(Base0); }
namespace n2 { struct C : Base0 {}; int f(Base0); }
namespace n3 { struct NoMatch {}; }

template <class T> concept CF = requires { f(mk<T>()); };
template <CF T> struct W {};
W<n1::A> a;
W<n1::D> d;
W<n2::C> c;
W<n1::A> again;

template <class T> concept Direct = requires { f(mk<T>()); };
static_assert(Direct<n2::C>);
static_assert(!CF<n3::NoMatch>);

template <class T> concept Short = sizeof(T) == 0 && requires { f(mk<T>()); };
static_assert(!Short<n1::A>);
