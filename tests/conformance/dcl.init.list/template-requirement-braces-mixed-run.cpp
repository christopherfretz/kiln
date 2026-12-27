// [expr.prim.req.general]: the inner braces were checked already, even
// when another part of the requirement depends on a parameter. Kiln
// keeps the earlier result for these mixed requirements (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ skip(clang): clang treats the braces as a substitution failure
//@ stdout: 11 of 11
extern "C" int printf(const char *, ...);
template <class T, class U> concept Same = __is_same(T, U);
template <class T, unsigned long N> concept SizeIs = sizeof(T) == N;
template <class T, class U> int g(T, U);

#define ROWS(X) \
  X(1, g(t, int{{i}})) \
  X(1, t + int{{i}})
int rows, good;
void check(int want, int got) { ++rows; good += want == got; }
#define CONCEPT(W, ...) check(W, requires(int i, T t) { __VA_ARGS__; });
#define LOCAL(W, ...) { int i = 1; T t = 1; bool b = requires { __VA_ARGS__; }; check(W, b); (void)t; }
#define VARIABLE(W, ...) check(W, requires(int i, T t) { requires requires { __VA_ARGS__; }; });
template <class T> void all() { ROWS(CONCEPT) ROWS(LOCAL) ROWS(VARIABLE) }

template <class T> concept Dependent = requires(int i) { { int{{i}} } -> Same<T>; };
template <class T> void compound(int i, T t) {
  check(1, requires { { g(t, int{{i}}) } -> Same<int>; });
  check(1, requires { { int{{i}} } -> SizeIs<sizeof(T)>; });
  check(1, requires { int{{(int)sizeof(sizeof(T))}}; });
  check(1, requires { int{{(int)sizeof(T)}}; });
}
int main() {
  all<int>();
  check(1, Dependent<int>);
  compound(1, 1);
  printf("%d of %d\n", good, rows);
}
