// [expr.prim.req.simple], [dcl.init.list]/3.9-10: `{{i}}` for a reference to a scalar is
// valid, so a requires-expression that holds it is true, in a template as outside. The
// pattern keeps the inner braces, and instantiation reads the list again; the warning
// about too many braces, a substitution failure for a list written with a dependent
// element, must not make it false there (WP-6441, WP-6583).
//@ expect: run
//@ std: c++20
//@ args: -w
//@ stdout: 1 1 1
//@ stdout: 111111
//@ stdout: 111111
//@ stdout: 111111
//@ stdout: 111111
extern "C" int printf(const char *, ...);
struct R { const int &r; };
struct Q { const int *const &r; };
struct S { const int &r; int n; };
template <class> int pick(...) { return 0; }
template <class> int pick(int) requires requires(int i) { R{{{i}}}; } { return 1; }
template <class T> int branch() {
  int i = 1;
  if constexpr (requires { R{{{i}}}; }) { R a{{{i}}}; i = 2; return a.r; }
  else return -1;
}
int plain() { int i = 1; if constexpr (requires { R{{{i}}}; }) return 1; else return -1; }

#define PLACES(...)                                                                                     \
  template <class> int constrained(...) { return 0; }                                                  \
  template <class> int constrained(int) requires requires(int i, int *q) { __VA_ARGS__; } { return 1; } \
  template <class> int if_constexpr() {                                                                 \
    int i = 1, *q = &i;                                                                                 \
    if constexpr (requires { __VA_ARGS__; }) return 1; else return 0;                                   \
  }                                                                                                     \
  template <class> bool variable = requires(int i, int *q) { __VA_ARGS__; };                            \
  template <class> int local() { int i = 1, *q = &i; bool b = requires { __VA_ARGS__; }; return b; }     \
  template <class T, bool B = requires(int i, int *q) { __VA_ARGS__; }> int argument() { return B; }     \
  template <class T> struct Member {                                                                    \
    template <class U> static constexpr bool v = requires(int i, int *q) { __VA_ARGS__; };              \
  };                                                                                                    \
  void all() {                                                                                          \
    printf("%d%d%d%d%d%d\n", constrained<int>(0), if_constexpr<int>(), variable<int>, local<int>(),     \
           argument<int>(), Member<int>::v<int>);                                                       \
  }
namespace same { PLACES(R{{{i}}}) }
namespace similar { PLACES(Q{{{q}}}) }
namespace first_of_two { PLACES(S{{{i}}, 2}) }
namespace scalar { PLACES(int{{i}}) }

int main() {
  printf("%d %d %d\n", pick<int>(0), branch<int>(), plain());
  same::all();
  similar::all();
  first_of_two::all();
  scalar::all();
}
