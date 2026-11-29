// The written-reference table (spec/ast.md §18): a member found through a
// member using-declaration records the UsingShadow in `found=` across every
// member-access form: implicit `this`, explicit `this->`, `o.m` / `p->m` /
// `(&o)->m`, qualified `DD::m` / `o.DD::m` / `p->DD::m`, pointer-to-member
// `&DD::m`, `&DD::g`, `&DD::h`, and `&DD::mt<int>` (inside and outside the
// class, including overloaded member functions), static members, member
// templates (function, static function, variable, class, alias), nested types
// and enumerators, anonymous-union IndirectFields, and overloaded member calls
// (shadow when the base overload wins, none when the derived overload wins).
// `Direct` is the control with no using-declarations.
//@ written-refs: member-using-shadow.refs
//@ std: c++20
struct B {
  using Ty = int;
  struct Inner { int v; };
  enum E { EV = 1 };
  int m;
  int g() { return 1; }
  int h() { return 2; }
  static int s;
  static int sf() { return 3; }
  union { int u; };
  template <class U> int mt(U) { return 5; }
  template <class U> static int smt(U) { return 6; }
  template <class U> static constexpr int vt = 7;
  template <class U> struct NT { U v; };
  template <class U> using AT = U *;
};

struct DD : B {
  using B::Ty;
  using B::Inner;
  using B::E;
  using B::EV;
  using B::m;
  using B::g;
  using B::h;
  using B::s;
  using B::sf;
  using B::u;
  using B::mt;
  using B::smt;
  using B::vt;
  using B::NT;
  using B::AT;
  int h(int) { return 4; }

  int f() {
    Ty a = EV;
    DD::Ty b = DD::EV;
    Inner in{1};
    DD::Inner in2{2};
    E e = EV;
    DD::E e2 = DD::EV;
    NT<int> nt{1};
    DD::NT<int> nt2{2};
    AT<int> at = nullptr;
    DD::AT<int> at2 = nullptr;
    auto pm = &DD::m;
    auto pg = &DD::g;
    int (DD::*ph0)() = &DD::h;
    int (DD::*ph1)(int) = &DD::h;
    auto pmt = &DD::mt<int>;
    auto psmt = &DD::smt<int>;
    return a + b + in.v + in2.v + e + e2 + nt.v + nt2.v + (at == at2)
         + m + this->m + DD::m
         + g() + this->g() + DD::g()
         + h() + h(1) + this->h() + this->h(1) + DD::h() + DD::h(1)
         + s + this->s + DD::s
         + sf() + this->sf() + DD::sf()
         + u + this->u + DD::u
         + mt(1) + mt<int>(1) + this->mt(1) + this->mt<int>(1) + DD::mt(1) + DD::mt<int>(1)
         + smt(1) + smt<int>(1) + this->smt(1) + this->smt<int>(1) + DD::smt(1) + DD::smt<int>(1)
         + vt<int> + this->vt<int> + DD::vt<int> + this->EV
         + (this->*pm) + (this->*pg)() + (this->*ph0)() + (this->*ph1)(1)
         + (this->*pmt)(1) + psmt(1);
  }
};

struct Direct : B {
  int f() {
    Ty a = EV;
    auto pm = &Direct::m;
    auto pg = &Direct::g;
    return a + m + this->m + Direct::m + g() + this->g() + Direct::g()
         + mt(1) + mt<int>(1) + vt<int>
         + (this->*pm) + (this->*pg)();
  }
};

int outside(DD dd, DD *pdd, Direct d, Direct *pd) {
  DD::Ty a = DD::EV;
  DD::Inner in{1};
  DD::E e = DD::EV;
  DD::NT<int> nt{1};
  DD::AT<int> at = nullptr;
  auto pm = &DD::m;
  auto pg = &DD::g;
  int (DD::*ph0)() = &DD::h;
  int (DD::*ph1)(int) = &DD::h;
  auto pmt = &DD::mt<int>;
  auto psmt = &DD::smt<int>;
  auto dm = &Direct::m;
  auto dg = &Direct::g;
  return a + in.v + e + nt.v + (at == nullptr)
       + dd.m + pdd->m + (&dd)->m + dd.DD::m + pdd->DD::m
       + dd.g() + pdd->g() + (&dd)->g() + dd.DD::g() + pdd->DD::g()
       + dd.h() + dd.h(1) + pdd->h() + pdd->h(1)
       + dd.s + pdd->s + DD::s
       + dd.sf() + pdd->sf() + DD::sf()
       + dd.u + pdd->u
       + dd.mt(1) + dd.mt<int>(1) + pdd->mt(1) + pdd->mt<int>(1) + dd.DD::mt(1) + dd.DD::mt<int>(1)
       + dd.smt(1) + dd.smt<int>(1) + pdd->smt(1) + pdd->smt<int>(1) + DD::smt(1) + DD::smt<int>(1)
       + dd.vt<int> + pdd->vt<int> + DD::vt<int>
       + dd.EV + pdd->EV
       + (dd.*pm) + (dd.*pg)() + (dd.*ph0)() + (dd.*ph1)(1) + (dd.*pmt)(1) + psmt(1)
       + d.m + pd->m + d.g() + pd->g() + d.mt<int>(1) + d.vt<int> + (d.*dm) + (d.*dg)();
}
