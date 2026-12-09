// [expr.prim.this]/2, [expr.prim.lambda.closure]/12 (WP-4814): inside a
// generic lambda's declarator (`-> decltype(...)`, `noexcept(...)`,
// `requires`), implicit `this` refers to the enclosing class's `this` rather
// than the lambda closure type, so overloaded implicit-`this` member calls and
// member template calls with dependent arguments resolve cleanly in both
// non-template and template classes.
//@ expect: run
//@ std: c++20

struct Base {
  long bov(int) noexcept { return 10; }
  char bov(double) { return 11; }
  template <class U> long btm(U) noexcept { return 12; }
};

struct NT : Base {
  int ov(int) noexcept { return 1; }
  double ov(double) { return 2.5; }
  short ov(int) const noexcept { return 3; }
  template <class U> int tm(U) noexcept { return 4; }

  auto r_this() { return [this](auto x) -> decltype(ov(x)) { return ov(x); }(1); }
  auto r_this_d() { return [this](auto x) -> decltype(ov(x)) { return ov(x); }(1.5); }
  auto r_ref() { return [&](auto x) -> decltype(ov(x)) { return ov(x); }(1); }
  auto r_none() { return [](auto x) -> decltype(ov(x)) { return 0; }(1); }
  auto r_star_mut() { return [*this](auto x) mutable -> decltype(ov(x)) { return ov(x); }(1); }
  auto r_star_unev() { return [*this](auto x) -> decltype(ov(x)) { return 0; }(1); }
  auto r_const() const { return [this](auto x) -> decltype(ov(x)) { return ov(x); }(1); }
  auto r_base() { return [this](auto x) -> decltype(bov(x)) { return bov(x); }(1); }
  auto r_tm() { return [this](auto x) -> decltype(tm(x)) { return tm(x); }(1); }
  auto r_base_tm() { return [this](auto x) -> decltype(btm(x)) { return btm(x); }(1); }
  auto r_nx() {
    auto f = [this](auto x) noexcept(noexcept(ov(x))) { return ov(x); };
    static_assert(noexcept(f(1)));
    static_assert(!noexcept(f(1.5)));
    return f(1);
  }
  auto r_req() {
    return [this](auto x) requires requires { ov(x); } { return ov(x); }(1);
  }
  auto r_nested() {
    return [this](auto a) {
      return [this](auto b) -> decltype(ov(b)) { return ov(b); }(a);
    }(1);
  }
};

template <class T> struct TemplNT : Base {
  int ov(int) noexcept { return 1; }
  double ov(double) { return 2.5; }
  short ov(int) const noexcept { return 3; }
  template <class U> int tm(U) noexcept { return 4; }

  auto r_this() { return [this](auto x) -> decltype(ov(x)) { return ov(x); }(1); }
  auto r_const() const { return [this](auto x) -> decltype(ov(x)) { return ov(x); }(1); }
  auto r_base() { return [this](auto x) -> decltype(bov(x)) { return bov(x); }(1); }
  auto r_tm() { return [this](auto x) -> decltype(tm(x)) { return tm(x); }(1); }
  auto r_nx() {
    auto f = [this](auto x) noexcept(noexcept(ov(x))) { return ov(x); };
    static_assert(noexcept(f(1)));
    static_assert(!noexcept(f(1.5)));
    return f(1);
  }
  auto r_req() {
    return [this](auto x) requires requires { ov(x); } { return ov(x); }(1);
  }
};

int main() {
  NT nt;
  static_assert(sizeof(nt.r_this()) == sizeof(int));
  static_assert(sizeof(nt.r_this_d()) == sizeof(double));
  static_assert(sizeof(nt.r_const()) == sizeof(short));
  static_assert(sizeof(nt.r_base()) == sizeof(long));
  if (nt.r_this() != 1 || nt.r_this_d() != 2.5 || nt.r_ref() != 1) return 1;
  if (nt.r_none() != 0 || nt.r_star_mut() != 1 || nt.r_star_unev() != 0) return 2;
  if (nt.r_const() != 3 || nt.r_base() != 10 || nt.r_tm() != 4 || nt.r_base_tm() != 12) return 3;
  if (nt.r_nx() != 1 || nt.r_req() != 1 || nt.r_nested() != 1) return 4;

  TemplNT<int> tnt;
  static_assert(sizeof(tnt.r_this()) == sizeof(int));
  static_assert(sizeof(tnt.r_const()) == sizeof(short));
  static_assert(sizeof(tnt.r_base()) == sizeof(long));
  if (tnt.r_this() != 1 || tnt.r_const() != 3 || tnt.r_base() != 10) return 5;
  if (tnt.r_tm() != 4 || tnt.r_nx() != 1 || tnt.r_req() != 1) return 6;
  return 0;
}
