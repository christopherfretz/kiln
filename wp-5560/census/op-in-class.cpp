using info = decltype(^^int);
struct S { int a; static int s; int g(); static int sg();
  static constexpr info a1() { return ^^a; }
  static constexpr info a2() { return ^^s; }
  static constexpr info a3() { return ^^g; }
  static constexpr info a4() { return ^^sg; }
  int c1() { return a; }
  int c2() { return s; }
  int c3() { return g(); }
  int c4() { return sg(); }
};
