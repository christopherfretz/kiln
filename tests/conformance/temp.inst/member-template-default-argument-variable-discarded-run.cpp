// [stmt.if]/2 (WP-6492): a default argument written in a discarded statement
// starts no variable that it names only as a template argument: of a lambda, a
// generic lambda, a local class's member function, a function declared there; nor does a
// local class's member initializer. clang starts them before clang 22, kiln
// with -fclang-compat=19 too.
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC 14 and 16 start them all
extern "C" int printf(const char *, ...);
int started[16];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int *P> struct A { int x = 1; };
int discarded() {
  if constexpr (false) {
    [](auto, int i = A<&v<1>>{}.x) { return i; };
    [](auto, int i = A<&v<2>>{}.x) { return i; }(0);
    [](int i = A<&v<3>>{}.x) { return i; }();
    struct Local {
      int m(int i = A<&v<4>>{}.x) { return i; }
      int k = A<&v<5>>{}.x;
    };
    int declared(int i = A<&v<6>>{}.x);
  }
  // The same place, not discarded.
  if constexpr (true)
    return [](auto, int i = A<&v<11>>{}.x) { return i; }(0);
  else
    return 0;
}
int main() {
  int bad = discarded() != 1;
  for (int i = 1; i < 16; ++i) {
    int want = i == 11 || (i <= 6 && __clang_major__ < 22);
    if (started[i] != want) {
      printf("%d started %d times\n", i, started[i]);
      bad = 1;
    }
  }
  return bad;
}
