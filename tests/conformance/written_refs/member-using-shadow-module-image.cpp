// Member using-shadow written-reference rows (`found=`) round-trip through a
// module declaration image, matching replay (`member-using-shadow-module-replay.cpp`).
//@ module: member_using_mod=Inputs/member_using_mod.cppm
//@ two-step
//@ written-refs: member-using-shadow-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image -w
//@ std: c++20
import member_using_mod;

int run(DD dd, DD *pdd) {
  DD::Ty a = DD::EV;
  DD::NT<int> nt{1};
  DT<int> dt{};
  auto pm = &DD::m;
  int (DD::*ph0)() = &DD::h;
  int (DD::*ph1)(int) = &DD::h;
  auto pmt = &DD::mt<int>;
  return a + nt.v + dd.m + pdd->m + (&dd)->m + dd.s + dd.f(&nt)
       + dd.mt(1) + dd.mt<int>(1) + dd.vt<int> + DD::vt<int>
       + dt.m + dt.f() + dt.mt<int>(1) + dt.vt<int> + DT<int>::vt<int>
       + (dd.*pm) + (dd.*ph0)() + (dd.*ph1)(1) + (dd.*pmt)(1);
}
