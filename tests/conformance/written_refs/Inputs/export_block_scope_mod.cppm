// The module unit of export-block-scope-image.cpp and
// export-block-scope-replay.cpp.
export module export_block_scope;
namespace M { export int g(double); export struct Z {}; }
export {
struct B {};
int g(int);
struct S { B f(); int h(); };
template <class T> struct P { B f(T); };
extern "C++" { struct Q { B q(); }; }
namespace in { struct B2 {}; struct T { B2 f(); B g(); }; }
}
using namespace M;
B S::f() { B b; return b; }
int S::h() { Z z; return g(1.5) + g(1); }
template <class T> B P<T>::f(T t) { B b; g(t); return b; }
in::B2 in::T::f() { B2 b; return b; }
B in::T::g() { B b; return b; }
