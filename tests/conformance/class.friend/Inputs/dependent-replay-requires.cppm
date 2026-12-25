export module drr;
export template <class Z> struct R;
export template <class Z> struct S;
export class C {
  C(int) {}
  static constexpr int p = 1;
  friend struct R<int>;
  friend struct S<int>;

public:
  C();
};
export template <class Z> struct R {
  static constexpr int v = requires { C(1); } ? 4 : 1;
  static int f() { return requires { C(1); } ? 4 : 1; }
  static int g(int) requires requires { C(1); };
  static char g(...);
};
export template <class Z> struct S {
  static constexpr int v = requires { C::p; } ? 4 : 1;
  static int f() { return requires { C::p; } ? 4 : 1; }
  static int g(int) requires requires { C::p; };
  static char g(...);
};
