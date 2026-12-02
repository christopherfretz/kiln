// [temp.expl.spec]/1, [expr.prim.lambda.general]: a lambda expression inside
// an explicit specialization's, partial specialization's, or explicit
// instantiation's template argument, parameter type, or trailing return type
// must not inherit the enclosing declaration's template header state
// (WP-3939). Found by a tooling client.
//@ expect: run
//@ std: c++23
//@ stdout: 1 2 3 15 25 30 4 5 42
#include <cstdio>

template <class> struct X {
  static constexpr int v = 0;
};
template <> struct X<decltype([] { int k2 = 0; return k2; }())> {
  static constexpr int v = 1;
};

// Nested lambda inside explicit specialization template argument.
template <> struct X<decltype([] {
  auto g = [] { double z = 3.0; return z; };
  return g();
}())> {
  static constexpr int v = 4;
};

// Generic lambda with a local class inside explicit specialization template argument.
template <> struct X<decltype([]<class U>(U u) {
  struct L { U m; };
  L l{u};
  return l.m;
}(1L))> {
  static constexpr int v = 5;
};

// Partial specialization with a lambda in its template argument.
template <class, class> struct P {
  static constexpr int v = 0;
};
template <class T> struct P<T, decltype([] { int a = 1; return a; }())> {
  static constexpr int v = 2;
};

// Explicit variable specialization with a lambda in its template argument.
template <class> int V = 0;
template <> int V<decltype([] { int a = 1; return a; }())> = 3;

// Explicit function specializations with lambdas in template-arg, param, return type.
template <class T> int f1(int);
template <> int f1<decltype([] { int y = 2; return y; }())>(int x) {
  return x + 10;
}

template <class T> int f2(int);
template <> int f2<int>(decltype([] { int y = 2; return y; }()) x) {
  return x + 20;
}

template <class T> int f3();
template <> auto f3<int>() -> decltype([] { int y = 2; return y; }()) {
  return 30;
}

// Explicit instantiation with a lambda in its template argument.
template <class T> struct Inst {
  T v = 42;
};
template struct Inst<decltype([] { int k = 0; return k; }())>;

int main() {
  Inst<int> inst;
  std::printf("%d %d %d %d %d %d %d %d %d\n",
              X<int>::v,
              P<double, int>::v,
              V<int>,
              f1<int>(5),
              f2<int>(5),
              f3<int>(),
              X<double>::v,
              X<long>::v,
              inst.v);
}
