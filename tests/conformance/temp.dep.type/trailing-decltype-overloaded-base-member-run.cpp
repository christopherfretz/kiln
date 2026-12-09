// [class.derived], [temp.inst]/3, [over.match.funcs]/4 (WP-4814): a member
// function's trailing return type, `noexcept`-specifier, or NSDMI inside a
// class (or class template instantiation) currently being defined already knows
// the class's base-clause, so calling an overloaded member function or member
// function template of a base class (non-dependent or dependent) converts the
// implicit object argument from the derived class to the base class.
//@ expect: run
//@ std: c++20

struct Base {
  long ov(int) noexcept { return 2; }
  char ov(double) { return 3; }
  short ov(int) const noexcept { return 4; }
  template <class U> long tm(U) noexcept { return 5; }
  template <class U> short tm(U) const { return 6; }
  long one(int) { return 7; }
};

struct DepBase {
  long dep_ov(int) noexcept { return 10; }
  char dep_ov(double) { return 11; }
  template <class U> long dep_tm(U) { return 12; }
};

struct NonTempl : Base {
  auto v() -> decltype(ov(1)) { return ov(1); }
  auto vc() const -> decltype(ov(1)) { return ov(1); }
  auto vd() -> decltype(ov(1.5)) { return ov(1.5); }
  auto w() -> decltype(tm(1)) { return tm(1); }
  auto wc() const -> decltype(tm(1)) { return tm(1); }
  auto u() -> decltype(one(1)) { return one(1); }
  auto nx1() noexcept(noexcept(ov(1))) -> int { return 0; }
  auto nx2() noexcept(noexcept(ov(1.5))) -> int { return 0; }
  int nsdmi1 = [this](auto x) -> decltype(ov(x)) { return ov(x); }(1);
  int nsdmi2 = [](auto x) -> decltype(ov(x)) { return 0; }(1);
};

template <class T> struct Small : Base {
  auto v() -> decltype(ov(1)) { return ov(1); }
  auto vc() const -> decltype(ov(1)) { return ov(1); }
  auto vd() -> decltype(ov(1.5)) { return ov(1.5); }
  auto w() -> decltype(tm(1)) { return tm(1); }
  auto wc() const -> decltype(tm(1)) { return tm(1); }
  auto u() -> decltype(one(1)) { return one(1); }
  auto nx1() noexcept(noexcept(ov(1))) -> int { return 0; }
  auto nx2() noexcept(noexcept(ov(1.5))) -> int { return 0; }
  int nsdmi1 = [this](auto x) -> decltype(ov(x)) { return ov(x); }(1);
  int nsdmi2 = [](auto x) -> decltype(ov(x)) { return 0; }(1);
};

template <class T> struct Mixed : Base, T {
  auto v() -> decltype(ov(1)) { return ov(1); }
  auto w() -> decltype(tm(1)) { return tm(1); }
  auto dv() -> decltype(this->dep_ov(1)) { return this->dep_ov(1); }
  auto dvd() -> decltype(this->dep_ov(1.5)) { return this->dep_ov(1.5); }
  auto dw() -> decltype(this->dep_tm(1)) { return this->dep_tm(1); }
  auto dnx1() noexcept(noexcept(this->dep_ov(1))) -> int { return 0; }
  auto dnx2() noexcept(noexcept(this->dep_ov(1.5))) -> int { return 0; }
  auto lam_ov() {
    return [this](auto x) -> decltype(ov(x)) { return ov(x); }(1);
  }
  auto lam_tm() {
    return [this](auto x) -> decltype(tm(x)) { return tm(x); }(1);
  }
  auto lam_nx() {
    auto f = [this](auto x) noexcept(noexcept(ov(x))) { return ov(x); };
    static_assert(noexcept(f(1)));
    static_assert(!noexcept(f(1.5)));
    return f(1);
  }
  auto lam_req() {
    return [this](auto x) requires requires { ov(x); } { return ov(x); }(1);
  }
};

int main() {
  NonTempl nt;
  static_assert(sizeof(nt.v()) == sizeof(long));
  static_assert(sizeof(nt.vc()) == sizeof(short));
  static_assert(sizeof(nt.vd()) == sizeof(char));
  static_assert(sizeof(nt.w()) == sizeof(long));
  static_assert(sizeof(nt.wc()) == sizeof(short));
  static_assert(sizeof(nt.u()) == sizeof(long));
  static_assert(noexcept(nt.nx1()));
  static_assert(!noexcept(nt.nx2()));
  if (nt.v() != 2 || nt.vc() != 4 || nt.vd() != 3) return 1;
  if (nt.w() != 5 || nt.wc() != 6 || nt.u() != 7) return 2;
  if (nt.nsdmi1 != 2 || nt.nsdmi2 != 0) return 3;

  Small<int> s;
  static_assert(sizeof(s.v()) == sizeof(long));
  static_assert(sizeof(s.vc()) == sizeof(short));
  static_assert(sizeof(s.vd()) == sizeof(char));
  static_assert(sizeof(s.w()) == sizeof(long));
  static_assert(sizeof(s.wc()) == sizeof(short));
  static_assert(sizeof(s.u()) == sizeof(long));
  static_assert(noexcept(s.nx1()));
  static_assert(!noexcept(s.nx2()));
  if (s.v() != 2 || s.vc() != 4 || s.vd() != 3) return 4;
  if (s.w() != 5 || s.wc() != 6 || s.u() != 7) return 5;
  if (s.nsdmi1 != 2 || s.nsdmi2 != 0) return 6;

  Mixed<DepBase> m;
  static_assert(sizeof(m.v()) == sizeof(long));
  static_assert(sizeof(m.w()) == sizeof(long));
  static_assert(sizeof(m.dv()) == sizeof(long));
  static_assert(sizeof(m.dvd()) == sizeof(char));
  static_assert(sizeof(m.dw()) == sizeof(long));
  static_assert(noexcept(m.dnx1()));
  static_assert(!noexcept(m.dnx2()));
  if (m.v() != 2 || m.w() != 5 || m.dv() != 10 || m.dvd() != 11 || m.dw() != 12) return 7;
  if (m.lam_ov() != 2 || m.lam_tm() != 5 || m.lam_nx() != 2 || m.lam_req() != 2) return 8;

  return 0;
}
