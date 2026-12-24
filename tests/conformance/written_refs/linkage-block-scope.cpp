// A linkage specification is no scope ([dcl.link]/2): a route's supplying
// scope is the namespace or translation unit around it (spec/ast.md §18.16),
// also in an out-of-line definition of a member declared inside the block
// (WP-5997: the block itself was recorded, and lookup stopped at it). Both
// languages, nested blocks, a specification without braces, a namespace in a
// block and a block in a namespace, an unnamed and an inline namespace in a
// block (which stay scopes), a class template, friends, a default member
// initializer, a default argument, a lambda, an enumeration, a member defined
// in a second block, and names a using-directive adds to the block's.
//@ written-refs: linkage-block-scope.refs
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
namespace M { int g(double); struct Z {}; }
extern "C++" {
struct B {};
int g(int);
enum E : int { e1 };
struct S { B f(); int h(); static B v; friend B k(B); int m = g(1); enum F : int; struct N; };
template <class T> struct P { B f(T); };
}
extern "C" { struct C { int f(); }; struct D {}; int c(int); }
extern "C" { extern "C++" { struct Deep { B f(); }; } }
extern "C" struct D *one(int);
extern "C++" struct One { B f(); } o;
using namespace M;
B S::f() { B b; return b; }
int S::h() { return [] { Z z; B b; return g(1.5) + g(1) + e1; }(); }
B S::v = B{};
B k(B b) { return b; }
enum S::F : int { x = sizeof(B) };
struct S::N : B { B b; };
template <class T> B P<T>::f(T t) { B b; g(t); return b; }
template struct P<int>;
int C::f() { D d; return c(2); }
B Deep::f() { return B(); }
B One::f() { return B(); }
extern "C++" { struct Second { B f(); int a(int); }; }
extern "C++" { B Second::f() { return B(); } inline int Second::a(int i = g(2)) { return i; } }

extern "C++" {
namespace in {
struct B2 {};
struct S { B2 f(); B g(); };
inline namespace v1 { struct I {}; struct T { I f(); }; }
namespace { struct U {}; struct V { U f(); }; }
}
}
namespace in { struct Later { B2 f(); B g(); }; }
in::B2 in::S::f() { B2 b; return b; }
B in::S::g() { B b; return b; }
in::I in::T::f() { I i; return i; }
in::U in::V::f() { U u; return u; }
in::B2 in::Later::f() { B2 b; return b; }
B in::Later::g() { B b; return b; }

namespace out {
struct A {};
extern "C++" { struct B3 {}; struct S { B3 f(); A g(); }; }
}
out::B3 out::S::f() { B3 b; return b; }
out::A out::S::g() { A a; return a; }
