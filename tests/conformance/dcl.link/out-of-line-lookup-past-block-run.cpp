// [dcl.link]/5, [basic.lookup.unqual], [namespace.udir]/3: a linkage
// specification has no scope, so lookup in an out-of-line definition of a
// member declared inside `extern "C++" { }` or `extern "C" { }` does not stop
// at the block. Here it finds the block's `g(int)` together with the
// `g(double)` that a using-directive after the block brings into the same
// namespace, and `g(1.5)` calls the latter (WP-5997: only the block's
// function was found). Each form of definition is in its own namespace.
//@ expect: run
//@ std: c++20

// At file scope, both languages.
namespace M { inline int g(double) { return 2; } inline int cg(double) { return 2; } }
extern "C++" {
struct Cxx { int f(); };
inline int g(int) { return 1; }
}
extern "C" {
struct C { int f(); };
inline int cg(int) { return 1; }
}
using namespace M;
int Cxx::f() { return g(1.5); }
int C::f() { return cg(1.5); }

#define BLOCK(...)                                                             \
  namespace M { constexpr int g(double) noexcept { return 2; } }               \
  extern "C++" {                                                               \
  __VA_ARGS__                                                                  \
  constexpr int g(int) noexcept(false) { return 1; }                           \
  }                                                                            \
  using namespace M;

namespace class_template {
BLOCK(template <class T> struct S { int f(); template <class U> int h(U); };)
template <class T> int S<T>::f() { return g(1.5); }
template <class T> template <class U> int S<T>::h(U) { return g(1.5); }
int f() { return S<int>().f(); }
int h() { return S<int>().h(0); }
}
namespace dependent_call {
namespace M { template <class T> int g(T) { return 2; } }
extern "C++" {
template <class T> struct S { int f(T); };
inline int g(...) { return 1; }
}
using namespace M;
template <class T> int S<T>::f(T t) { return g(t); }
int f() { return S<int>().f(0); }
}
namespace specialization {
BLOCK(template <class T> struct S { int f(); };)
template <> int S<int>::f() { return g(1.5); }
int f() { return S<int>().f(); }
}
namespace requires_clause {
BLOCK(template <class T> struct S { int f() requires(sizeof(T) == 4); };)
template <class T> int S<T>::f() requires(sizeof(T) == 4) { return g(1.5); }
int f() { return S<int>().f(); }
}
namespace mem_initializer {
BLOCK(struct S { int m; S(); };)
S::S() : m(g(1.5)) {}
int f() { return S().m; }
}
namespace static_member {
BLOCK(struct S { static int m; template <class T> static int t; };)
int S::m = g(1.5);
template <class T> int S::t = g(1.5);
int f() { return S::m; }
int h() { return S::t<int>; }
}
namespace default_argument {
BLOCK(struct S { int f(int); };)
int S::f(int a = g(1.5)) { return a; }
int f() { return S().f(); }
}
namespace declarator {
BLOCK(struct S { int f(char (&)[2]) noexcept; int h(); };)
int S::f(char (&)[g(1.5)]) noexcept(noexcept(g(1.5))) { return 2; }
auto S::h() -> decltype(g(1.5)) { return 2; }
int f() { char c[2]; return S().f(c); }
int h() { return S().h(); }
}
namespace trailing_type {
namespace M { struct R { int v = 2; }; inline R g(double) { return R(); } }
extern "C++" {
struct S { M::R f(); };
inline int g(int) { return 1; }
}
using namespace M;
auto S::f() -> decltype(g(1.5)) { return {}; }
int f() { return S().f().v; }
}
namespace second_block {
BLOCK(struct S { int f(); };)
extern "C++" {
int S::f() { return g(1.5); }
}
int f() { return S().f(); }
}
namespace nested_blocks {
namespace M { inline int g(double) { return 2; } }
extern "C++" {
inline int g(int) { return 1; }
extern "C" { extern "C++" { struct S { int f(); }; } }
}
using namespace M;
int S::f() { return g(1.5); }
int f() { return S().f(); }
}
namespace nested_class {
BLOCK(template <int> struct V { static constexpr int v = 0; };
      template <> struct V<1> { static constexpr int v = 1; };
      template <> struct V<2> { static constexpr int v = 2; };
      struct S { struct N; struct B; };)
struct S::N { int f() { return g(1.5); } };
struct S::B : V<g(1.5)> {};
int f() { return S::N().f(); }
int h() { return S::B::v; }
}
namespace enumeration {
BLOCK(struct S { enum E : int; enum class F : int; };)
enum S::E : int { K = g(1.5) };
enum class S::F : int { K = g(1.5) };
int f() { return S::K; }
int h() { return int(S::F::K); }
}
namespace conversion {
BLOCK(struct S { operator int(); };)
S::operator int() { return g(1.5); }
int f() { return S(); }
}
namespace lambda {
BLOCK(struct S { int f(); };)
int S::f() { return [] { return g(1.5); }(); }
int f() { return S().f(); }
}
namespace befriended_member {
BLOCK(struct S { int f(); }; struct Q { friend int S::f(); };)
int S::f() { return g(1.5); }
int f() { return S().f(); }
}
namespace operator_call {
namespace M { struct Q {}; }
extern "C++" {
struct S { int f(); };
struct P {};
inline int operator+(P, int) { return 1; }
}
namespace M { inline int operator+(P, double) { return 2; } }
using namespace M;
int S::f() { return P() + 1.5; }
int f() { return S().f(); }
}
namespace overload_address {
BLOCK(struct S { int f(); };)
int S::f() { int (*p)(double) = g; return p(1.5); }
int f() { return S().f(); }
}
namespace not_viable {
namespace M { inline int g(const char *) { return 2; } }
extern "C++" {
struct S { int f(); };
inline int g(int) { return 1; }
}
using namespace M;
int S::f() { return g("x"); }
int f() { return S().f(); }
}
// A namespace inside the block: its functions and variables too.
extern "C++" {
namespace inside { int f(); extern int v; struct S { int f(); }; }
inline int ig(int) { return 1; }
}
namespace M { inline int ig(double) { return 2; } }
int inside::f() { return ig(1.5); }
int inside::v = ig(1.5);
int inside::S::f() { return ig(1.5); }

int main() {
  int n = 0;
  int r[] = {Cxx().f(), C().f(), class_template::f(), class_template::h(),
             dependent_call::f(), specialization::f(), requires_clause::f(),
             mem_initializer::f(), static_member::f(), static_member::h(),
             default_argument::f(), declarator::f(), declarator::h(),
             trailing_type::f(), second_block::f(), nested_blocks::f(),
             nested_class::f(), nested_class::h(), enumeration::f(),
             enumeration::h(), conversion::f(), lambda::f(),
             befriended_member::f(), operator_call::f(), overload_address::f(),
             not_viable::f(), inside::f(), inside::v, inside::S().f()};
  // The exit code is the number of the first form that found another function.
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
