// A variable's initialization follows each construction into the run of
// its constexpr constructor (WP-5115, spec/ast.md §18.14.11), as the key
// path's body closure does: its ctor-initializers, written and implicit,
// its body, the default arguments of the constructors these run, the
// default member initializers they use, and the constexpr functions they
// call. A `noexcept` operator in that run charges the variable, whatever
// its type: a class template's default member initializer, default
// argument or ctor-initializer is resolved once at its definition, and
// after `pre` has computed `W<long>`'s exception specification no read
// scope or declaration extent sees the `noexcept` again. So an `int`
// variable template (`E1`) charges like one of type `T` (`T1`) and like the
// same construction read by a key directly (`K1`), and so do the same
// initializer through a base class (`E2`) or a member subobject (`E3`)
// of a class template, a static data member (`E4`) and an aggregate's
// default member initializer (`E5`). The twin over a clean exception
// specification (`WN`) charges too (conservative, `CE1`: the rule proves
// no exception specification); a default member initializer that reads
// nothing (`CE2`) or a clean constant (`CE3`) stays complete.
//
// Section 3 (r2) covers the rest of the run, each with the key reading
// the construction directly: the default argument of a constructor that an
// implicit base or member initialization runs (`EA2`, `EA4`, key `KA2`); a
// default member initializer that calls a lambda (`EL`, key `KL`), a
// function template specialization (`EM1`), a constexpr function (`EM2`)
// or a static member function (`EM3`); and a written mem-initializer
// (`EQ1`, key `KQ1`); and a virtual override that the default member
// initializer calls through a base reference, since a construction runs
// every virtual member of its class (`EV`, key `KV`). Their clean twins
// agree with the key path: complete (`CA2`, `CA4`, `CM1`-`CM3`, `CQ1`,
// `CEV`, keys `CKA2`, `CKM1`, `CKQ1`, `CKV`), except the lambda, which both
// paths charge (conservative, `CL`, key `CKL`).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-nsdmi.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T, T V> struct IC { static constexpr T value = V; };
// `pre` computes `W<long>`'s exception specification first.
constexpr bool pre = noexcept(W<long>());

template <class U> struct Dk {
  int v = noexcept(W<long>()) ? 1 : 2;
  constexpr Dk() {}
};

// 1. Charged (`unaccounted=1`).
template <class T> constexpr int w1 = Dk<int>().v;
template <class T> using E1 = IC<int, w1<T>>;
using e1 = E1<int>;
template <class T> constexpr T t1 = Dk<int>().v;
template <class T> using T1 = IC<T, t1<T>>;
using tt1 = T1<int>;
template <class T> using K1 = IC<int, Dk<int>().v + 0 * sizeof(T)>;
using k1 = K1<int>;
template <class U> struct Db : Dk<int> { constexpr Db() {} };
template <class T> constexpr int w2 = Db<int>().v;
template <class T> using E2 = IC<int, w2<T>>;
using e2 = E2<int>;
template <class U> struct Dm { Dk<int> m; constexpr Dm() {} };
template <class T> constexpr int w3 = Dm<int>().m.v;
template <class T> using E3 = IC<int, w3<T>>;
using e3 = E3<int>;
template <class T> struct Sm { static constexpr int k = Dk<int>().v; };
template <class T> using E4 = IC<int, Sm<T>::k>;
using e4 = E4<int>;
template <class U> struct Da { int v = noexcept(W<long>()) ? 1 : 2; };
template <class T> constexpr int w5 = Da<int>{}.v;
template <class T> using E5 = IC<int, w5<T>>;
using e5 = E5<int>;

// 2. Clean twins: a `noexcept` over a clean exception specification
// charges too (conservative); the others stay complete.
struct WN { WN() noexcept; };
template <class U> struct Dc {
  int v = noexcept(WN()) ? 1 : 2;
  constexpr Dc() {}
};
template <class T> constexpr int cw1 = Dc<int>().v;
template <class T> using CE1 = IC<int, cw1<T>>;
using ce1 = CE1<int>;
template <class U> struct Dn {
  int v = 1;
  constexpr Dn() {}
};
template <class T> constexpr int cw2 = Dn<int>().v;
template <class T> using CE2 = IC<int, cw2<T>>;
using ce2 = CE2<int>;
constexpr int one = 1;
template <class U> struct Do {
  int v = one;
  constexpr Do() {}
};
template <class T> constexpr int cw3 = Do<int>().v;
template <class T> using CE3 = IC<int, cw3<T>>;
using ce3 = CE3<int>;

// 3. The whole constructor run (r2): charged (`unaccounted=1`) ...
template <class U> struct A1 {
  int v;
  constexpr A1(int x = noexcept(W<long>()) ? 1 : 2) : v(x) {}
};
template <class U> struct A2 : A1<int> { constexpr A2() {} };
template <class T> constexpr int wa2 = A2<int>().v;
template <class T> using EA2 = IC<int, wa2<T>>;
using ea2 = EA2<int>;
template <class U> struct A4 { A1<int> m; constexpr A4() {} };
template <class T> constexpr int wa4 = A4<int>().m.v;
template <class T> using EA4 = IC<int, wa4<T>>;
using ea4 = EA4<int>;
template <class T> using KA2 = IC<int, A2<int>().v + 0 * sizeof(T)>;
using ka2 = KA2<int>;
template <class U> constexpr bool f() { return noexcept(W<long>()); }
constexpr bool g() { return noexcept(W<long>()); }
struct S { static constexpr bool h() { return noexcept(W<long>()); } };
template <class U> struct L1 {
  int v = [] { return noexcept(W<long>()); }() ? 1 : 2;
  constexpr L1() {}
};
template <class U> struct M1 { int v = f<int>() ? 1 : 2; constexpr M1() {} };
template <class U> struct M2 { int v = g() ? 1 : 2; constexpr M2() {} };
template <class U> struct M3 { int v = S::h() ? 1 : 2; constexpr M3() {} };
template <class T> constexpr int wl = L1<int>().v;
template <class T> using EL = IC<int, wl<T>>;
using el = EL<int>;
template <class T> using KL = IC<int, L1<int>().v + 0 * sizeof(T)>;
using kl = KL<int>;
template <class T> constexpr int wm1 = M1<int>().v;
template <class T> using EM1 = IC<int, wm1<T>>;
using em1 = EM1<int>;
template <class T> constexpr int wm2 = M2<int>().v;
template <class T> using EM2 = IC<int, wm2<T>>;
using em2 = EM2<int>;
template <class T> constexpr int wm3 = M3<int>().v;
template <class T> using EM3 = IC<int, wm3<T>>;
using em3 = EM3<int>;
template <class U> struct Q1 {
  int v;
  constexpr Q1() : v(noexcept(W<long>()) ? 1 : 2) {}
};
template <class T> constexpr int wq1 = Q1<int>().v;
template <class T> using EQ1 = IC<int, wq1<T>>;
using eq1 = EQ1<int>;
template <class T> using KQ1 = IC<int, Q1<int>().v + 0 * sizeof(T)>;
using kq1 = KQ1<int>;
struct VB { constexpr virtual bool f() const { return false; } };
struct VD : VB {
  constexpr bool f() const override { return noexcept(W<long>()); }
};
constexpr bool callf(const VB& b) { return b.f(); }
template <class U> struct V1 { int v = callf(VD()) ? 1 : 2; constexpr V1() {} };
template <class T> constexpr int wv = V1<int>().v;
template <class T> using EV = IC<int, wv<T>>;
using ev = EV<int>;
template <class T> using KV = IC<int, V1<int>().v + 0 * sizeof(T)>;
using kv = KV<int>;

// ... and their clean twins, which agree with the key path.
template <class U> struct CA1 {
  int v;
  constexpr CA1(int x = one + 1) : v(x) {}
};
template <class U> struct CA2s : CA1<int> { constexpr CA2s() {} };
template <class T> constexpr int cwa2 = CA2s<int>().v;
template <class T> using CA2 = IC<int, cwa2<T>>;
using ca2 = CA2<int>;
template <class U> struct CA4s { CA1<int> m; constexpr CA4s() {} };
template <class T> constexpr int cwa4 = CA4s<int>().m.v;
template <class T> using CA4 = IC<int, cwa4<T>>;
using ca4 = CA4<int>;
template <class T> using CKA2 = IC<int, CA2s<int>().v + 0 * sizeof(T)>;
using cka2 = CKA2<int>;
template <class U> constexpr bool cf() { return true; }
constexpr bool cg() { return true; }
struct CS { static constexpr bool h() { return true; } };
template <class U> struct CL1 {
  int v = [] { return true; }() ? 1 : 2;
  constexpr CL1() {}
};
template <class U> struct CM1s { int v = cf<int>() ? 1 : 2; constexpr CM1s() {} };
template <class U> struct CM2s { int v = cg() ? 1 : 2; constexpr CM2s() {} };
template <class U> struct CM3s { int v = CS::h() ? 1 : 2; constexpr CM3s() {} };
template <class T> constexpr int cwl = CL1<int>().v;
template <class T> using CL = IC<int, cwl<T>>;
using cl = CL<int>;
template <class T> using CKL = IC<int, CL1<int>().v + 0 * sizeof(T)>;
using ckl = CKL<int>;
template <class T> constexpr int cwm1 = CM1s<int>().v;
template <class T> using CM1 = IC<int, cwm1<T>>;
using cm1 = CM1<int>;
template <class T> using CKM1 = IC<int, CM1s<int>().v + 0 * sizeof(T)>;
using ckm1 = CKM1<int>;
template <class T> constexpr int cwm2 = CM2s<int>().v;
template <class T> using CM2 = IC<int, cwm2<T>>;
using cm2 = CM2<int>;
template <class T> constexpr int cwm3 = CM3s<int>().v;
template <class T> using CM3 = IC<int, cwm3<T>>;
using cm3 = CM3<int>;
template <class U> struct CQ1s { int v; constexpr CQ1s() : v(one) {} };
template <class T> constexpr int cwq1 = CQ1s<int>().v;
template <class T> using CQ1 = IC<int, cwq1<T>>;
using cq1 = CQ1<int>;
template <class T> using CKQ1 = IC<int, CQ1s<int>().v + 0 * sizeof(T)>;
using ckq1 = CKQ1<int>;
struct CVD : VB { constexpr bool f() const override { return true; } };
template <class U> struct CV1 { int v = callf(CVD()) ? 1 : 2; constexpr CV1() {} };
template <class T> constexpr int cwv = CV1<int>().v;
template <class T> using CEV = IC<int, cwv<T>>;
using cev = CEV<int>;
template <class T> using CKV = IC<int, CV1<int>().v + 0 * sizeof(T)>;
using ckv = CKV<int>;
