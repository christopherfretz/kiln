// [expr.prim.req.general]/5, [dcl.init.list]/3.9: `int{{i}}` in a requirement
// that depends on no template parameter is valid, with a warning about its
// braces, as outside a template. The instantiation starts from the kept braces
// again, and that warning, a substitution failure for clang, must not make the
// requirement false. A requirement that depends on a parameter is substituted,
// and there the warning does fail it, as clang has it (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 1 1
//@ stdout: ok 45
extern "C" int printf(const char *, ...);
struct R { const int &r; };
struct N { int n; };
struct S { const int &r; int n; };
extern int (*p)(const int &);
template <class T, class U> concept Same = __is_same(T, U);
template <class T, class U> int g(T, U);

template <class> int pick(...) { return 0; }
template <class> int pick(int) requires requires(int i) { R{{{i}}}; } { return 1; }
template <class T> int branch() {
  int i = 1;
  if constexpr (requires { R{{{i}}}; }) {
    R a{{{i}}};
    i = 2;
    return a.r;
  } else {
    return -1;
  }
}
int plain() {
  int i = 1;
  if constexpr (requires { R{{{i}}}; }) return 1;
  else return -1;
}

#define ROWS(X) \
  X(1, int{{i}}) \
  X(1, new int{{i}}) \
  X(1, new int[1]{{{i}}}) \
  X(1, N{{{i}}}) \
  X(1, R{{{i}}}) \
  X(1, S({{i}}, 2)) \
  X(1, p({{i}})) \
  X(1, i = {{i}}) \
  X(0, int{{t}}) \
  X(0, T{{i}}) \
  X(0, N{{{t}}}) \
  X(0, g(t, int{{i}})) \
  X(0, t + int{{i}})

int rows, good;
void check(int want, int got) { ++rows; good += want == got; }
#define CONCEPT(W, ...) check(W, requires(int i, T t) { __VA_ARGS__; });
#define LOCAL(W, ...) { int i = 1; T t = 1; bool b = requires { __VA_ARGS__; }; check(W, b); (void)t; }
#define VARIABLE(W, ...) check(W, requires(int i, T t) { requires requires { __VA_ARGS__; }; });
template <class T> void all() { ROWS(CONCEPT) ROWS(LOCAL) ROWS(VARIABLE) }

template <class T> concept Compound = requires(int i) { { int{{i}} } -> Same<int>; };
template <class T> concept Dependent = requires(int i) { { int{{i}} } -> Same<T>; };
template <class T> bool variable = requires(int i) { int{{i}}; };
template <class T> struct M { template <class U> static constexpr bool v = requires(int i) { new int{{i}}; }; };
template <class T, bool B = requires(int i) { S({{i}}, 2); }> int targ() { return B; }
template <class T> bool lambda(T t) {
  int i = 1;
  return [&](auto) { return requires { int{{i}}; }; }(t);
}

int main() {
  printf("%d %d %d\n", pick<int>(0), branch<int>(), plain());
  all<int>();
  check(1, Compound<int>);
  check(0, Dependent<int>);
  check(1, variable<int>);
  check(1, M<int>::v<int>);
  check(1, targ<int>());
  check(1, lambda(1));
  if (good == rows) printf("ok %d\n", good);
  else printf("%d of %d\n", good, rows);
}
