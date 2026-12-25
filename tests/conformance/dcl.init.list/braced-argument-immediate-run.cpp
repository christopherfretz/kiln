// [dcl.init.list]/3.2, [class.temporary]/4, [expr.const]/16: the constant of
// an immediate function's call initializes a by-value parameter from braces,
// and the parameter is destroyed once, as with a constructor (WP-6441).
//@ skip(clang): clang 22 and 19 never destroy such a parameter
//@ expect: run
//@ std: c++20
//@ stdout: ok 27
extern "C" int printf(const char *, ...);
int destroyed;
struct Q {
  int v;
  consteval Q(int x) : v(x) {}
  constexpr ~Q() {
    if (!__builtin_is_constant_evaluated()) ++destroyed;
  }
};
consteval Q make(int x) { return Q(x); }
int value(Q x) { return x.v; }
#define ROWS(X) \
  X(1, value({make(1)})) X(2, value({(make(1))})) X(3, value({(0, make(1))})) X(4, value({true ? make(1) : make(2)})) \
  X(5, value({static_cast<Q>(make(1))})) X(6, value({Q(1)})) X(7, value({Q{make(1)}})) X(8, value({1})) X(9, Q{make(1)}.v)
int good;
#define RUN(N, ...) { \
  destroyed = 0; \
  int r = __VA_ARGS__; \
  if (r == 1 && destroyed == 1) ++good; \
  else printf("%s %d: %d, %d destroyed\n", where, N, r, destroyed); }
void outside(const char *where) { ROWS(RUN) }
template <class> void function(const char *where) { ROWS(RUN) }
template <class> struct Class { void f(const char *where) { ROWS(RUN) } };
int main() {
  outside("outside");
  function<int>("function template");
  Class<int>().f("class template");
  printf("ok %d\n", good);
}
