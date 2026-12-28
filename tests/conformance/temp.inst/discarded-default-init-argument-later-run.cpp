// [temp.inst]/8, /11 (WP-6439): a variable that a default argument or default
// member initializer names as a template argument, itself or through a function
// template, is started when the initializer is used outside a discarded
// statement, although a use in one instantiated the initializer first. Three
// ways: the argument depends on the parameter, does not, and is written in
// the initializer of another default argument.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 does not start the variable for the later use, clang 19 not v<4>; GCC 14 starts all
extern "C" int printf(const char *, ...);
bool started[7];
int start(int n) {
  started[n] = true;
  return n;
}
template <int N> int v = start(N);
template <int *> struct Address { int one = 1; };
template <int N> int f() { return v<N>; }
template <int (*)()> struct Function { int one = 1; };
template <int N> struct Argument {
  int m;
  Argument(int, int a = Address<&v<N>>{}.one, int b = Function<&f<N + 1>>{}.one) : m(a + b) {}
};
template <int N> struct Member {
  int x;
  int a = Address<&v<N>>{}.one, b = Function<&f<N + 1>>{}.one;
};
template <class T> struct Fixed {
  int x;
  int a = Address<&v<4>>{}.one;
};
template <int N> struct Within {
  int m;
  Within(int, int a = Member<N>(1).a) : m(a) {}
};
inline void discarded() {
  if constexpr (false) {
    (void)Argument<0>(1);
    (void)Member<2>(1);
    (void)Fixed<int>(1);
    (void)Within<5>(1);
  }
}
int later() { return Argument<0>(1).m + Member<2>(1).a + Fixed<int>(1).a + Within<5>(1).m; }
int main() {
  int bad = 0;
  for (int i = 0; i < 7; ++i)
    if (!started[i]) {
      printf("%d not started\n", i);
      bad = 1;
    }
  return bad;
}
