// [temp.inst]/8, [basic.def.odr]/8 (WP-6464): a generic lambda in the default argument of a local
// class's member function or in a member initializer, and directly in the body, of a function
// template. The instantiation of the function starts the variable that the lambda's default argument
// names as a template argument; a template that is never instantiated starts nothing. GCC 14 and 16
// start all four, clang 22 and 19 none. So too for the body of a lambda in the default argument of
// one in an unevaluated operand, whose own default argument starts nothing there.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 and 19 start none of them
//@ skip(gcc): GCC 14 and 16 start v<4> and v<6> too
extern "C" int printf(const char *, ...);
int started[8];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int *P> struct A { int x = 1; };
template <class T> int in_template(T) {
  struct L {
    int member(int i = [](auto, int j = A<&v<1>>{}.x) { return j; }(0)) { return i; }
    int data = [](auto, int j = A<&v<2>>{}.x) { return j; }(0);
  };
  return L{}.member() + L{}.data + [](auto, int j = A<&v<3>>{}.x) { return j; }(0);
}
template <class T> int in_operand(T) {
  return sizeof([](int i = [] { return A<&v<5>>{}.x; }() + A<&v<6>>{}.x) { return i; });
}
template <class T> int never(T) {
  struct L {
    int member(int i = [](auto, int j = A<&v<4>>{}.x) { return j; }(0)) { return i; }
  };
  return L{}.member();
}
int main() {
  int wrong = in_template(0) != 3 || in_operand(0) != 1;
  for (int i = 1; i < 8; ++i)
    if (started[i] != (i <= 3 || i == 5)) {
      printf("%d started %d times\n", i, started[i]);
      wrong = 1;
    }
  return wrong;
}
