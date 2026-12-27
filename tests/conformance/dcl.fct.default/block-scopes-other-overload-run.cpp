// [dcl.fct.default]/4, [over.match.viable]/2: a declaration that has no
// default argument in its own scope is not viable for a call with fewer
// arguments, so another overload is called. clang calls the first one with
// the default (8) of the other scope, without a diagnostic, in two cases: the
// block under an init-statement, and an instantiated body when the first
// declaration of the function is in a block. A requires-expression is false
// here and true in clang. GCC agrees with kiln. See docs/status/deviations.md.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 print 8 for every 50 and 1 for every 0
//@ stdout: if 50 else 50 constexpr 50 for 50 range 50 switch 50 constant 50 instantiated 50 50 50 50 50 50 requires 0 0
extern "C" int printf(const char *, ...);
int pick(int, int b) { return b; }
int pick(long) { return 50; }
constexpr int value(int, int b) { return b; }
constexpr int value(long) { return 50; }

void statements(int n) {
  if (int pick(int, int = 8); n) { int pick(int, int); int pick(long); printf("if %d ", pick(0)); }
  if (int pick(int, int = 8); !n) {} else { int pick(int, int); int pick(long); printf("else %d ", pick(0)); }
  if constexpr (int pick(int, int = 8); true) { int pick(int, int); int pick(long); printf("constexpr %d ", pick(0)); }
  for (int pick(int, int = 8); n; n = 0) { int pick(int, int); int pick(long); printf("for %d ", pick(0)); }
  int one[1] = {};
  for (int pick(int, int = 8); int x : one) { int pick(int, int); int pick(long); printf("range %d ", pick(x)); }
  switch (int pick(int, int = 8); n) { default: int pick(int, int); int pick(long); printf("switch %d ", pick(0)); }
}
constexpr int constant() {
  if (constexpr int value(int, int = 8); true) { constexpr int value(int, int); constexpr int value(long); return value(0); }
}
static_assert(constant() == 50);

// No declaration of d1 to d7 precedes the instantiations.
template <class T> int sibling() { { int d1(T, T = 8); } { int d1(T, T); int d1(long); return d1(T(0)); } }
template <class T> int nested() { int d2(T, T = 8); { int d2(T, T); int d2(long); return d2(T(0)); } }
template <class T> struct Class {
  int member() { { int d3(T, T = 8); } { int d3(T, T); int d3(long); return d3(T(0)); } }
};
// The declaration need not be dependent, nor the call.
template <class T> int plain() { { int d4(int, int = 8); } { int d4(int, int); int d4(long); return d4(T(0)); } }
template <class T> int plain_call() { { int d5(int, int = 8); } { int d5(int, int); int d5(long); return d5(0); } }
template <class T> bool requires_block() { { int d7(T = 1); } { int d7(T); return requires { d7(); }; } }
int d8(int);
template <class T> bool requires_if(T n) { if (int d8(T = 1); n) { int d8(T); return requires { d8(); }; } return true; }
template int sibling<int>();
template int nested<int>();
template struct Class<int>;
template int plain<int>();
template int plain_call<int>();
template bool requires_block<int>();
template bool requires_if<int>(int);
auto generic = [](auto a) {
  using T = decltype(a);
  int d6(T, T = 8);
  { int d6(T, T); int d6(long); return d6(T(0)); }
};

int main() {
  statements(1);
  printf("constant %d ", constant());
  printf("instantiated %d %d %d %d %d %d ", sibling<int>(), nested<int>(), Class<int>().member(), plain<int>(), plain_call<int>(), generic(0));
  printf("requires %d %d\n", requires_block<int>(), requires_if<int>(1));
}

int d1(int, int b) { return b; }
int d1(long) { return 50; }
int d2(int, int b) { return b; }
int d2(long) { return 50; }
int d3(int, int b) { return b; }
int d3(long) { return 50; }
int d4(int, int b) { return b; }
int d4(long) { return 50; }
int d5(int, int b) { return b; }
int d5(long) { return 50; }
int d6(int, int b) { return b; }
int d6(long) { return 50; }
