// [temp.nondep]/1, [namespace.udecl]: the name of a block-scope
// using-declaration whose qualifier is not dependent is bound where the
// template is defined, so an instantiation's calls, addresses and nested
// functions do not see a declaration that follows the template. A dependent
// qualifier is looked up for each specialization, and argument-dependent
// lookup finds the later function as in any dependent call (WP-6501).
//@ expect: run
//@ stdout: 1 1 1 1 1 1 2 3 7
extern "C" int printf(const char *, ...);
namespace d {
int g(long) { return 1; }
struct K { int v = 1; };
}
template <class T> int call(T t) { using d::g; return g(t); }
template <class T> int address(T t) {
  using d::g;
  auto *p = &g;
  return p(t);
}
template <class T> int lambda(T t) {
  using d::g;
  return [&] { return g(t); }();
}
template <class T> int generic(T t) {
  return [](auto x) { using d::g; return g(x); }(t);
}
template <class T> int local(T t) {
  using d::g;
  struct L { static int f(T x) { return g(x); } };
  return L::f(t);
}
template <class T> int conflict(T t) {
  using d::g;
  int g(int, int);
  return g(t);
}
template <class T> int adl(T t) { using d::g; return g(t); }
template <class T> int dependent(T) { using T::E::later; return static_cast<int>(later); }
template <class T> int completed(T) { using d::K; return K{}.v + T::extra; }
namespace d {
int g(int) { return 9; }
int g(int, int);
int g(K) { return 2; }
struct M { enum class E { later = 3 }; static constexpr int extra = 6; };
}
int main() {
  printf("%d %d %d %d %d %d %d %d %d\n", call(1), address(1), lambda(1), generic(1), local(1),
         conflict(1), adl(d::K{}), dependent(d::M{}), completed(d::M{}));
}
