// The odr-use probe table (WP-5133, spec/ast.md §29.6.9): one row per
// annotated entity, in seven groups. An annotation `@<tag> "<key>"` gives
// the standard's answer for the entity with that declaration key:
//   Y   odr-used: the contract must answer used (or unknown, see Y?)
//   N   not odr-used: the contract must answer not-used
//   N+  not odr-used: the contract over-approximates (spec/ast.md §29.6.7)
//   N~  not odr-used: the full plan answers not-used, this stage
//       over-approximates (default member initializers, template units)
//   Y?  odr-used: the contract answers unknown (a trivial destructor)
// `@LINE` in a key is the annotation's own line, `@PREV` the line before it. A `//# group <name>` line starts a group. The test fails on any
// under-approximation (a Y row answered not-used) and on any row whose
// answer is not its tag's.

namespace std {
using size_t = decltype(sizeof 0);
class type_info {
public:
  virtual ~type_info();
};
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
template <class R, class...> struct coroutine_traits {
  using promise_type = typename R::promise_type;
};
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  static coroutine_handle from_address(void *) noexcept;
  void *address() const noexcept;
};
template <class P> struct coroutine_handle {
  static coroutine_handle from_address(void *) noexcept;
  static coroutine_handle from_promise(P &) noexcept;
  void *address() const noexcept;
  operator coroutine_handle<>() const noexcept;
};
struct suspend_never {
  bool await_ready() const noexcept { return true; }
  void await_suspend(coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
} // namespace std

//# group variables
const int v_c1 = 1;                    // @N "v_c1"
constexpr int v_c2 = 2;                // @N "v_c2"
constexpr int v_c3 = 3;                // @Y "v_c3"
int v_g1;                              // @Y "v_g1"
int v_g2;                              // @Y "v_g2"
int v_g3;                              // @Y "v_g3"
int v_g4;                              // @Y "v_g4"
const int v_cd = 5;                    // @N "v_cd"
const int v_cm = 6;                    // @N "v_cm"
int v_nc;                              // @N+ "v_nc"
constexpr int v_arr[2] = {1, 2};       // @N "v_arr"
struct VS { int m; };
struct VM { int m; mutable int mu; };
constexpr VS v_s{1};                   // @N "v_s"
constexpr VM v_smu{1, 2};              // @Y "v_smu"
const VS v_copy{1};                    // @Y "v_copy"
const volatile int v_vol = 1;          // @Y "v_vol"
constexpr int v_cond1 = 1;             // @N "v_cond1"
constexpr int v_cond2 = 2;             // @N "v_cond2"
int v_g5;                              // @Y "v_g5"
int &v_ref = v_g5;                     // @N "v_ref"
thread_local int v_tl;                 // @Y "v_tl"
static int v_st;                       // @Y "v_st"
constexpr int v_targ = 3;              // @N "v_targ"
template <int> struct VTA {};
int v_sz;                              // @N "v_sz"
int v_dt;                              // @N "v_dt"
int v_dmi_f1();                        // @N~ "v_dmi_f1()"
int v_dmi_var;                         // @N~ "v_dmi_var"
struct VD1 { int x = v_dmi_f1(); int y = v_dmi_var; }; // never constructed
int v_dmi_f3();                        // @N~ "v_dmi_f3()"
struct VD3 { int x = v_dmi_f3(); VD3() : x(1) {} };
VD3 v_d3;
int v_dmi_f4();                        // @N~ "v_dmi_f4()"
struct VD4 { int x = v_dmi_f4(); int y; };
VD4 v_d4{1, 2};
int v_dmi_f5();                        // @Y "v_dmi_f5()"
struct VD5 { int x = v_dmi_f5(); };
VD5 v_d5;
int g1_vars(bool b) {
  int a = v_c1 + v_c2;
  const int *p = &v_c3;
  a += v_g1;
  v_g2 = a;
  int *q = &v_g3;
  int &r = v_g4;
  v_cd;
  (void)v_cd;
  a += (v_cm, v_cm);
  v_nc;
  a += v_arr[1] + v_s.m + v_smu.mu;
  VS c = v_copy;
  a += v_vol;
  a += b ? v_cond1 : v_cond2;
  a += v_ref + v_tl + v_st;
  VTA<v_targ> t;
  a += sizeof(v_sz) + sizeof(decltype(v_dt));
  int l_read = 1;                      // @Y "g1_vars(bool)::l_read"
  int l_unused = 0;                    // @N "g1_vars(bool)::l_unused"
  const int l_c = 3;                   // @N "g1_vars(bool)::l_c"
  int l_cap = 1;                       // @Y "g1_vars(bool)::l_cap"
  int l_refcap = 1;                    // @Y "g1_vars(bool)::l_refcap"
  const int l_ccap = 2;                // @N "g1_vars(bool)::l_ccap"
  static int l_static;                 // @Y "g1_vars(bool)::l_static"
  a += l_read + l_c;
  auto f = [l_cap] { return l_cap; };
  auto g = [&l_refcap] { return l_refcap; };
  auto h = [] { return l_ccap; };
  ++l_static;
  return a + *p + *q + r + c.m + f() + g() + h() + (void(t), 0);
}

//# group functions
void f_call();                         // @Y "f_call()"
void f_addr();                         // @Y "f_addr()"
void f_decay();                        // @Y "f_decay()"
void f_ref();                          // @Y "f_ref()"
int f_ov(int);                         // @Y "f_ov(int)"
int f_ov(long);                        // @N "f_ov(long)"
namespace fn { struct A {}; void f_adl(A); } // @Y "fn::f_adl(fn::A)"
struct FM {
  void mem();                          // @Y "FM::mem()"
  static void smem();                  // @Y "FM::smem()"
  void pmem();                         // @Y "FM::pmem()"
  void never();                        // @N "FM::never()"
};
struct FV1 { virtual void f(); };     // @Y "FV1::f()"
struct FV2 { virtual void f(); virtual void g(); }; // @Y "FV2::f()" @Y "FV2::g()"
struct FP {
  virtual void pv() = 0;               // @N "FP::pv()"
  virtual void pq() = 0;               // @Y "FP::pq()"
  virtual void pa() = 0;               // @N "FP::pa()"
};
int f_sz();                            // @N "f_sz()"
int f_dt();                            // @N "f_dt()"
int f_nx();                            // @N "f_nx()"
struct FQ {};
FQ f_tid();                            // @N "f_tid()"
struct FPoly { virtual ~FPoly(); };
FPoly &f_tidp();                       // @Y "f_tidp()"
int f_req();                           // @N "f_req()"
int f_concept();                       // @N "f_concept()"
template <class T> concept FC = sizeof(f_concept()) > 0 && requires { f_concept(); };
constexpr bool f_rc() { return true; } // @N+ "f_rc()"
template <class T> requires(f_rc()) void f_constrained(T) {}
constexpr int f_k1() { return 1; }     // @Y "f_k1()"
constexpr int f_k2() { return 2; }     // @Y "f_k2()"
constexpr int f_k3() { return 3; }     // @Y "f_k3()"
constexpr int f_k4() { return 4; }     // @Y "f_k4()"
constexpr int f_k5() { return 5; }     // @Y "f_k5()"
constexpr int f_k6() { return 6; }     // @Y "f_k6()"
constexpr int f_k7() { return 8; }     // @Y "f_k7()"
constexpr bool f_k8() { return true; } // @Y "f_k8()"
consteval int f_k9() { return 9; }     // @Y "f_k9()"
constexpr int f_k10() { return 10; }   // @Y "f_k10()"
constexpr int f_k11() { return 11; }   // @Y "f_k11()"
constexpr int f_kv = f_k1();
static_assert(f_k2() == 2);
int f_karr[f_k3()];
template <int> struct FT {};
FT<f_k4()> f_kt;
enum FE { f_ke = f_k5() };
struct FB { int b : f_k6(); };
alignas(f_k7()) char f_kal;
void f_kne() noexcept(f_k8());
int f_kim = f_k9();
constexpr int f_kc() {
  if consteval {
    return f_k10();
  }
  return 0;
}
int f_kcase(int x) {
  switch (x) {
  case f_k11():
    return 1;
  }
  return 0;
}
int f_lam();                           // @Y "f_lam()"
int f_cs();                            // @N "f_cs()"
constexpr int f_csz() { return sizeof(f_cs()); }
void f_disc1();                        // @N "f_disc1()"
void f_disc2();                        // @N "f_disc2()"
void f_disc3();                        // @N "f_disc3()"
template <class T> void f_disc_t(T t) {
  if constexpr (false) {
    f_disc2();
  }
  if constexpr (sizeof(T) > 64) {
    t.f_disc_dep();
  }
}
int f_da1();                           // @Y "f_da1()"
int f_da2();                           // @N "f_da2()"
int f_da3();                           // @N "f_da3()"
int f_da4();                           // @Y "f_da4()"
int f_da5();                           // @Y "f_da5()"
void f_dcall1(int = f_da1());
void f_dcall2(int = f_da2());
void f_dcall3(int = f_da3());
struct FDA {
  void m(int = f_da4());
  FDA(int = f_da5());
};
void f_oa(int);                        // @Y "f_oa(int)"
void f_oa(long);                       // @N "f_oa(long)"
template <void (*)()> struct FTA {};
void f_ta();                           // @Y "f_ta()"
int f_lsz();                           // @Y "f_lsz()"
void f_taken();                        // @Y "f_taken()"
int f_left();                          // @Y "f_left()"
int f_udx();                           // @N "f_udx()"
void f_ud(int = sizeof(f_udx()));
int f_trx();                           // @N "f_trx()"
auto f_tr() -> decltype(f_trx());
int f_sik();                           // @N "f_sik()"
struct FSI { static const int k = sizeof(f_sik()); };
struct FX { ~FX(); };                  // @Y "FX::~FX()"
struct FF { friend void f_friend(FF) {} }; // @Y "f_friend(FF)"
namespace fu { void f_u(); }           // @Y "fu::f_u()"
using fu::f_u;
int f_nest_outer();                    // @N "f_nest_outer()"
void f_nest_in();                      // @Y "f_nest_in()"
void f_pat1();                         // @N~ "f_pat1()"
int f_pat2;                            // @N~ "f_pat2"
template <class T> void f_never(T) {
  f_pat1();
  f_pat2 = 1;
}
void g2_functions(FM &m, FP &p, FV2 &) {
  f_call();
  void (*a)() = &f_addr;
  void (*b)() = f_decay;
  void (&c)() = f_ref;
  (void)f_ov(1);
  f_adl(fn::A{});
  m.mem();
  FM::smem();
  void (FM::*pm)() = &FM::pmem;
  p.pv();
  p.FP::pq();
  void (FP::*pa)() = &FP::pa;
  int s = sizeof(f_sz()) + sizeof(decltype(f_dt())) + noexcept(f_nx());
  (void)typeid(f_tid());
  (void)typeid(f_tidp());
  s += requires { f_req(); };
  s += FC<int>;
  f_constrained(1);
  using L = decltype([] { return f_lam(); });
  if constexpr (false) {
    f_disc1();
  }
  if constexpr (true) {
  } else {
    f_disc3();
  }
  f_disc_t(0);
  f_dcall1();
  f_dcall2(1);
  FDA d;
  d.m();
  void (*oa)(int) = f_oa;
  FTA<f_ta> ta;
  s += sizeof([] { return f_lsz(); });
  if constexpr (true) {
    f_taken();
  }
  s += (f_left(), 0);
  f_ud();
  s += FSI::k;
  FX *fx = nullptr;
  fx->~FX();
  f_friend(FF{});
  f_u();
  s += sizeof(f_nest_outer(), [] { f_nest_in(); return 0; }());
  (void)oa; (void)ta;
  (void)a; (void)b; (void)c; (void)pm; (void)pa; (void)s;
}

//# group implicit
struct IS { IS(); IS(int); IS(const IS &); IS(IS &&); ~IS(); };
// @Y "IS::IS()" @Y "IS::IS(int)" @Y "IS::IS(const IS &)" @Y "IS::IS(IS &&)" @Y "IS::~IS()"
struct IT { IT(); ~IT(); };            // @Y "IT::IT()" @Y "IT::~IT()"
struct IMem { IMem(); ~IMem(); };      // @Y "IMem::IMem()" @Y "IMem::~IMem()"
struct IBase { IBase(); ~IBase(); };   // @Y "IBase::IBase()" @Y "IBase::~IBase()"
struct IDer : IBase { IDer(); IMem m; };
IDer::IDer() {}
struct IArr { IArr(); ~IArr(); };      // @Y "IArr::IArr()" @Y "IArr::~IArr()"
struct IArg { IArg(); IArg(const IArg &); ~IArg(); }; // @Y "IArg::IArg(const IArg &)"
void i_take(IArg);
struct IThr { IThr(); IThr(const IThr &); ~IThr(); };
// @Y "IThr::IThr()" @Y "IThr::IThr(const IThr &)" @Y "IThr::~IThr()"
struct IStat { IStat(); ~IStat(); };   // @Y "IStat::IStat()" @Y "IStat::~IStat()"
struct INs { INs(); ~INs(); };         // @Y "INs::INs()" @Y "INs::~INs()"
INs i_ns;
struct IDel { IDel(int); IDel(); };    // @Y "IDel::IDel(int)"
IDel::IDel() : IDel(1) {}
struct IInhB { IInhB(int); };          // @Y "IInhB::IInhB(int)"
struct IInh : IInhB { using IInhB::IInhB; };
struct IPr { IPr(); IPr(const IPr &); IPr(IPr &&); ~IPr(); };
// @N "IPr::IPr(const IPr &)" @N "IPr::IPr(IPr &&)"
IPr i_mk();
struct ISel { ISel(int); ISel(double); }; // @N "ISel::ISel(double)"
struct ITriv { int x; };
// @Y? "ITriv::~ITriv()"
struct IConv { operator int() const; };         // @Y "IConv::operator int() const"
struct ICtor { ICtor(int); };                   // @Y "ICtor::ICtor(int)"
void i_ctor_take(ICtor);
struct IOp {
  IOp operator+(const IOp &) const;             // @Y "IOp::operator+(const IOp &) const"
  int operator[](int) const;                    // @Y "IOp::operator[](int) const"
  int operator()() const;                       // @Y "IOp::operator()() const"
  IOp *operator->();                            // @Y "IOp::operator->()"
  bool operator==(const IOp &) const;           // @Y "IOp::operator==(const IOp &) const"
  int m;
};
struct IAsg { IAsg &operator=(const IAsg &); }; // @Y "IAsg::operator=(const IAsg &)"
struct IAsgH { IAsg a; };                       // @Y "IAsgH::operator=(const IAsgH &)"
struct IAsgN { IAsgN &operator=(const IAsgN &) = default; }; // @N "IAsgN::operator=(const IAsgN &)"
struct INew {
  INew();                                       // @Y "INew::INew()"
  ~INew();                                      // @Y "INew::~INew()"
  static void *operator new(std::size_t);       // @Y "INew::operator new(unsigned long)"
  static void operator delete(void *);          // @Y "INew::operator delete(void *)"
  static void *operator new[](std::size_t);     // @Y "INew::operator new[](unsigned long)"
  static void operator delete[](void *);        // @Y "INew::operator delete[](void *)"
};
struct INewU {
  INewU();
  static void *operator new(std::size_t);       // @N "INewU::operator new(unsigned long)"
};
struct IIt {
  int operator*() const;                        // @Y "IIt::operator*() const"
  IIt &operator++();                            // @Y "IIt::operator++()"
  bool operator!=(const IIt &) const;           // @Y "IIt::operator!=(const IIt &) const"
};
struct IRng { IIt begin(); IIt end(); };        // @Y "IRng::begin()" @Y "IRng::end()"
namespace ina {
struct R {};
int *begin(R &);                                // @Y "ina::begin(ina::R &)"
int *end(R &);                                  // @Y "ina::end(ina::R &)"
}
struct ITB {
  template <int I> int get() const { return I; } // @Y "ITB::get() const"
};
template <> struct std::tuple_size<ITB> { static constexpr std::size_t value = 2; };
template <std::size_t I> struct std::tuple_element<I, ITB> { using type = int; };
// @Y "ITB::get<0>() const" @Y "ITB::get<1>() const"
struct ICap { ICap(); ICap(const ICap &); ~ICap(); };
// @Y "ICap::ICap(const ICap &)" @Y "ICap::~ICap()"
struct IRefCap { IRefCap(); IRefCap(const IRefCap &); }; // @N "IRefCap::IRefCap(const IRefCap &)"
void i_cleanup(int *);                          // @Y "i_cleanup(int *)"
struct IAl {
  IAl();
  ~IAl();
  void *operator new(std::size_t);              // @Y "IAl::operator new(unsigned long)"
  void operator delete(void *);                 // @Y "IAl::operator delete(void *)"
};
IAl::IAl() {}
struct IAd {
  ~IAd();
  void operator delete(void *);                 // @Y "IAd::operator delete(void *)"
};
IAd::~IAd() {}
struct IAn {
  IAn();
  ~IAn();
  void *operator new(std::size_t);              // @N "IAn::operator new(unsigned long)"
  void operator delete(void *);                 // @N "IAn::operator delete(void *)"
};
struct IVd {
  virtual ~IVd();                               // @Y "IVd::~IVd()"
  void operator delete(void *);                 // @Y "IVd::operator delete(void *)"
};
IVd::~IVd() {}
struct IExp { explicit IExp(int); };           // @Y "IExp::IExp(int)"
struct ISp {
  bool operator<(const ISp &) const;            // @Y "ISp::operator<(const ISp &) const"
  ISp operator~() const;                        // @Y "ISp::operator~() const"
  ISp &operator+=(const ISp &);                 // @Y "ISp::operator+=(const ISp &)"
};
struct IAD { IAD &operator=(const IAD &) = default; }; // @Y "IAD::operator=(const IAD &)"
struct IMem2 { ~IMem2(); };                     // @Y "IMem2::~IMem2()"
struct IHolder { IMem2 m; };                    // @Y "IHolder::~IHolder()"
IS i_move(IS &s) { return static_cast<IS &&>(s); }
int g3_implicit(IOp &o, IRng &rng, ina::R &r2) {
  IS local;
  IS(2);
  IS copy = local;
  IT();
  IArr arr[2];
  IArg a;
  i_take(a);
  try {
    throw IThr();
  } catch (IThr t) {
  }
  static IStat st;
  IInh inh(3);
  IPr p = i_mk();
  ISel sel(1);
  ITriv triv;
  int n = IConv();
  i_ctor_take(1);
  IOp sum = o + o;
  n += o[1] + o() + o->m + (o != sum);
  IAsgH h1, h2;
  h1 = h2;
  INew *pn = new INew;
  delete pn;
  INew *pa = new INew[2];
  delete[] pa;
  for (int x : rng) n += x;
  for (int x : r2) n += x;
  auto [b0, b1] = ITB{};
  ICap cap;
  auto lc = [cap] {};
  IRefCap rc;
  auto lr = [&rc] {};
  int c __attribute__((cleanup(i_cleanup))) = 0;
  auto l1 = [] { return 1; };                   // @Y "g3_implicit(IOp &, IRng &, ina::R &)::(lambda at probes.cpp:@LINE:13)::operator()() const"
  auto l2 = [] { return 2; };                   // @N "g3_implicit(IOp &, IRng &, ina::R &)::(lambda at probes.cpp:@LINE:13)::operator()() const"
  int (*fp)() = [] { return 3; };               // @Y "g3_implicit(IOp &, IRng &, ina::R &)::(lambda at probes.cpp:@LINE:17)::operator int (*)()() const"
  n += l1() + fp();
  (void)static_cast<IExp>(1);
  ISp sp1, sp2;
  n += sp1 < sp2;
  sp1 += ~sp2;
  IAD ad1, ad2;
  ad1 = ad2;
  {
    IHolder hold;
  }
  (void)triv; (void)lc; (void)lr; (void)l2; (void)sel; (void)p;
  return n + b0 + b1 + c;
}

//# group coroutines
struct CAw {
  bool await_ready() const noexcept;            // @Y "CAw::await_ready() const"
  void await_suspend(std::coroutine_handle<>) const noexcept; // @Y "CAw::await_suspend(std::coroutine_handle<void>) const"
  void await_resume() const noexcept;           // @Y "CAw::await_resume() const"
};
struct CTr { CAw operator co_await() const; };  // @Y "CTr::operator co_await() const"
struct CTask {
  struct promise_type {
    promise_type();                             // @Y "CTask::promise_type::promise_type()"
    ~promise_type();                            // @Y "CTask::promise_type::~promise_type()"
    CTask get_return_object();                  // @Y "CTask::promise_type::get_return_object()"
    static CTask get_return_object_on_allocation_failure(); // @Y "CTask::promise_type::get_return_object_on_allocation_failure()"
    std::suspend_never initial_suspend();       // @Y "CTask::promise_type::initial_suspend()"
    std::suspend_never final_suspend() noexcept; // @Y "CTask::promise_type::final_suspend()"
    void return_value(int);                     // @Y "CTask::promise_type::return_value(int)"
    void unhandled_exception();                 // @Y "CTask::promise_type::unhandled_exception()"
    std::suspend_never yield_value(int);        // @Y "CTask::promise_type::yield_value(int)"
    CTr await_transform(int);                   // @Y "CTask::promise_type::await_transform(int)"
    static void *operator new(std::size_t) noexcept; // @Y "CTask::promise_type::operator new(unsigned long)"
    static void operator delete(void *);        // @Y "CTask::promise_type::operator delete(void *)"
  };
};
CTask g4_coro() {
  co_await 1;
  co_yield 2;
  co_return 3;
}

//# group templated
template <class T> struct TC {
  void f() {}                                   // @Y "TC::f()"
  void g() {}                                   // @N "TC::g()"
};
// @Y "TC<int>::f()" @N "TC<int>::g()"
template <class T> void t_fn(T) {}              // @Y "t_fn(type-parameter-0-0)"
// @Y "t_fn<int>(int)"
template <class T> T t_vt = T();                // @Y "t_vt"
// @Y "t_vt<int>"
template <class T> auto t_sf(T t) -> decltype(t.zz()); // @N "t_sf(type-parameter-0-0)"
void t_sf(...);                                 // @Y "t_sf(...)"
constexpr int t_dta1() { return 1; }            // @Y "t_dta1()"
int t_dta2();                                   // @Y "t_dta2()"
constexpr int t_dta3() { return 3; }            // @Y "t_dta3()"
int t_dta4();                                   // @Y "t_dta4()"
constexpr int t_dta5() { return 5; }            // @Y "t_dta5()"
constexpr int t_dtan() { return 6; }            // @N+ "t_dtan()"
template <int N = t_dta1()> int t_d1() { return N; }
template <int (*P)() = &t_dta2> int t_d2() { return 0; }
template <int N = t_dta3()> struct t_D3 { int v = N; };
template <int (*P)() = t_dta4> struct t_D4 {};
template <int N = t_dta5()> constexpr int t_d5 = N;
template <int N = t_dtan()> int t_dn() { return N; }
struct H {
  template <class U> static char test(U *);     // @N "H::test(type-parameter-0-0 *)"
  static long test(...);                        // @N "H::test(...)"
  static const bool v = sizeof(test<int>(nullptr)) == 1; // @N "H::v"
};
// @N "H::test<int>(int *)"
template <class T> struct TC2 { static int s; };
template <class T> int TC2<T>::s = 0;
// @Y "TC2<int>::s"
int g5_templated() {
  TC<int> c;
  c.f();
  t_fn(1);
  int *p = &t_vt<int>;
  t_sf(1);
  t_D3<> d3;
  t_D4<> d4;
  (void)d4;
  ++TC2<int>::s;
  return t_d1() + t_d2() + d3.v + t_d5<> + *p;
}
// The members of a closure an instantiation rebuilt roll up to the pattern
// closure's (spec/ast.md §29.6.5).
template <class T> int t_cl() {
  auto l = [] { return 1; }; // @Y "t_cl()::(lambda at probes.cpp:@LINE:12)::operator auto (*)()() const" @Y "t_cl()::(lambda at probes.cpp:@LINE:12)::__invoke()"
  // @Y "t_cl<int>()::(lambda at probes.cpp:@PREV:12)::operator int (*)()() const" @Y "t_cl<int>()::(lambda at probes.cpp:@PREV:12)::__invoke()"
  int (*fp)() = l;
  return fp();
}
template <class T> int t_gl() {
  auto l = [](auto x) { return x; }; // @Y "t_gl()::(lambda at probes.cpp:@LINE:12)::operator auto (*)(type-parameter-1-0)() const" @Y "t_gl()::(lambda at probes.cpp:@LINE:12)::__invoke(type-parameter-1-0)"
  // @Y "t_gl<int>()::(lambda at probes.cpp:@PREV:12)::operator auto (*)(type-parameter-0-0)() const" @Y "t_gl<int>()::(lambda at probes.cpp:@PREV:12)::__invoke<int>(int)"
  int (*fp)(int) = l;
  return fp(1);
}
struct TM {
  template <class T> static int mf() {
    int (*fp)() = [] { return 2; }; // @Y "TM::mf()::(lambda at probes.cpp:@LINE:19)::operator auto (*)()() const" @Y "TM::mf()::(lambda at probes.cpp:@LINE:19)::__invoke()"
    return fp();
  }
};
template <class T> int t_nl() {
  return [] { // @N "t_nl()::(lambda at probes.cpp:@LINE:10)::operator auto (*)()() const" @N "t_nl()::(lambda at probes.cpp:@LINE:10)::__invoke()"
    int (*fp)() = [] { return 3; }; // @Y "t_nl()::(lambda at probes.cpp:@PREV:10)::operator()() const::(lambda at probes.cpp:@LINE:19)::__invoke()"
    return fp();
  }();
}
template <class T> int t_up() {
  auto l = [] { return 4; }; // @Y "t_up()::(lambda at probes.cpp:@LINE:12)::operator auto (*)()() const" @Y "t_up()::(lambda at probes.cpp:@LINE:12)::__invoke()"
  return (+l)();
}
template <class T> struct TN {
  int (*fp)() = [] { return 5; }; // @Y "TN::(lambda at probes.cpp:@LINE:17)::operator auto (*)()() const" @Y "TN::(lambda at probes.cpp:@LINE:17)::__invoke()"
};
TN<int> t_tn;
template <class T> int t_da(int (*fp)() = [] { return 6; }) { return fp(); } // @Y "(lambda at probes.cpp:@LINE:43)::__invoke()"
// A static or thread_local local of a templated function, named where
// the instantiation keeps the definition's node (D3): every copy of it
// is used, and the pattern's variable through them.
template <int *> struct TX {};
template <int> struct TI {};
template <class T> int t_s1() {
  static int s; // @Y "t_s1()::s" @Y "t_s1<int>()::s"
  TX<&s> x;
  (void)x;
  return 0;
}
template <class T> int t_s2() {
  static int s; // @Y "t_s2()::s" @Y "t_s2<int>()::s"
  int a[&s != nullptr ? 2 : 1];
  return (int)sizeof a;
}
template <class T> int t_s3() {
  static int s; // @Y "t_s3()::s" @Y "t_s3<int>()::s"
  auto l = [](auto) { TX<&s> x; (void)x; return 0; };
  return l(1);
}
template <class T> int t_s4() {
  static int s; // @Y "t_s4()::s" @Y "t_s4<int>()::s"
  auto l = [](auto) { int a[&s != nullptr ? 2 : 1]; return (int)sizeof a; };
  return l(1);
}
template <class T> int *t_s5() {
  static int s; // @Y "t_s5()::s" @Y "t_s5<int>()::s"
  auto l = [](auto) { return &s; };
  return l(1);
}
template <class T> int *t_tl() {
  thread_local int s; // @Y "t_tl()::s" @Y "t_tl<int>()::s"
  auto l = [](auto) { return &s; };
  return l(1);
}
struct TO {
  template <class T> static int g() {
    static int s; // @Y "TO::g()::s" @Y "TO::g<int>()::s"
    auto l = [](auto) { TX<&s> x; (void)x; return 0; };
    return l(1);
  }
};
template <class T> struct TCM {
  int m() {
    static int s; // @Y "TCM::m()::s" @Y "TCM<int>::m()::s"
    TX<&s> x;
    (void)x;
    return 0;
  }
};
template <class T> int t_nn() {
  static int s; // @Y "t_nn()::s" @Y "t_nn<int>()::s"
  auto o = [](auto) { auto i = [](auto) { TX<&s> x; (void)x; return 0; }; return i(1); };
  return o(1);
}
template <class T> int t_lc() {
  struct L {
    static int m() {
      static int s; // @Y "t_lc()::L::m()::s" @Y "t_lc<int>()::L::m()::s"
      TX<&s> x;
      (void)x;
      return 0;
    }
  };
  return L::m();
}
template <class T> int t_al() {
  static int s; // @Y "t_al<int>()::s"
  using Y = TX<&s>;
  Y y;
  (void)y;
  return 0;
}
template <class T> int t_u1() {
  static int s; // @N "t_u1()::s" @N "t_u1<int>()::s"
  decltype(s) y = 0;
  return y + (int)sizeof(s) + (int)alignof(decltype(s)) + noexcept(s);
}
template <class T> int t_u2() {
  static int s; // @Y "t_u2<int>()::s"
  return (int)sizeof(TX<&s>);
}
template <class T> int t_ce() {
  static constexpr int s = 3; // @N+ "t_ce<int>()::s"
  TI<s> x;
  (void)x;
  return 0;
}
template <class T> int t_dc() {
  static int s; // @N+ "t_dc<int>()::s"
  if constexpr (sizeof(T) == 1) {
    TX<&s> x;
    (void)x;
  }
  return 0;
}
template <class T> int t_never() {
  static int s; // @N~ "t_never()::s"
  TX<&s> x;
  (void)x;
  return 0;
}
// A block-scope `extern` names the namespace-scope variable, declared
// before the template (F9) or after it (P2); the instantiation's own
// declaration declares it.
int t_f9; // @Y "t_f9"
template <class T> int t_ex1() {
  extern int t_f9;
  TX<&t_f9> x;
  (void)x;
  return 0;
}
int g5b_ex1 = t_ex1<int>();
template <class T> int t_ex2() {
  extern int t_p2;
  TX<&t_p2> x;
  (void)x;
  return 0;
}
int g5b_ex2 = t_ex2<int>();
int t_p2; // @Y "t_p2"
// A block-scope function declaration as the `cleanup` function (F11).
template <class T> int t_cu() {
  void t_f11(int *);
  int v __attribute__((cleanup(t_f11))) = 0;
  return v;
}
int g5b_cu = t_cu<int>();
void t_f11(int *) {} // @Y "t_f11(int *)"
// A static data member named by a class member access (F13).
struct TSM { static int sm; }; // @Y "TSM::sm"
TSM t_sm_o;
template <class T> int t_ma() {
  TX<&t_sm_o.sm> x;
  (void)x;
  return 0;
}
int g5b_ma = t_ma<int>();
int g5b_templated() {
  return t_cl<int>() + t_gl<int>() + TM::mf<int>() + t_nl<int>() + t_up<int>() + t_da<int>() + t_s1<int>() +
         t_s2<int>() + t_s3<int>() + t_s4<int>() + *t_s5<int>() + *t_tl<int>() + TO::g<int>() + TCM<int>().m() +
         t_nn<int>() + t_lc<int>() + t_al<int>() + t_u1<int>() + t_u2<int>() + t_ce<int>() + t_dc<int>();
}

//# group instantiated
void n_call();                                  // @Y "n_call()"
void n_addr();                                  // @Y "n_addr()"
int n_var;                                      // @Y "n_var"
int n_write;                                    // @Y "n_write"
const int n_const = 3;                          // @N~ "n_const"
int n_ref;                                      // @Y "n_ref"
struct NS { NS(); ~NS(); };                     // @Y "NS::NS()" @Y "NS::~NS()"
struct NT { NT(int); ~NT(); };                  // @Y "NT::NT(int)" @Y "NT::~NT()"
struct NN {
  NN();                                         // @Y "NN::NN()"
  ~NN();                                        // @Y "NN::~NN()"
  static void *operator new(std::size_t);       // @Y "NN::operator new(unsigned long)"
  static void operator delete(void *);          // @Y "NN::operator delete(void *)"
};
struct NI {
  int operator*() const;                        // @Y "NI::operator*() const"
  NI &operator++();                             // @Y "NI::operator++()"
  bool operator!=(const NI &) const;            // @Y "NI::operator!=(const NI &) const"
};
struct NR { NI begin(); NI end(); };            // @Y "NR::begin()" @Y "NR::end()"
NR n_rng;                                       // @Y "n_rng"
struct NO {
  NO operator+(const NO &) const;               // @Y "NO::operator+(const NO &) const"
  operator bool() const;                        // @Y "NO::operator bool() const"
  int m;
  void mf();                                    // @Y "NO::mf()"
  static int sm;                                // @Y "NO::sm"
};
NO n_o;                                         // @Y "n_o"
constexpr int n_bound() { return 4; }           // @Y "n_bound()"
void n_cleanup(int *);                          // @Y "n_cleanup(int *)"
constexpr int n_targ() { return 2; }            // @Y "n_targ()"
template <int> struct NA {};
int n_lam();                                    // @Y "n_lam()"
int n_dflt();                                   // @Y "n_dflt()"
void n_with_dflt(int = n_dflt());               // @Y "n_with_dflt(int)"
struct NThr { NThr(); NThr(const NThr &); ~NThr(); }; // @Y "NThr::NThr()" @Y "NThr::~NThr()"
struct NCv { NCv(int); };                       // @Y "NCv::NCv(int)"
void n_take_cv(NCv);                            // @Y "n_take_cv(NCv)"
void n_disc();                                  // @N+ "n_disc()"
struct NV { virtual void vf(); };               // @Y "NV::vf()"
void n_vcall(NV &);                             // @Y "n_vcall(NV &)"
int n_sizeof();                                 // @N "n_sizeof()"
int n_decl();                                   // @N "n_decl()"
int n_static_init();                            // @Y "n_static_init()"
int n_capture;                                  // @Y "n_capture"
int n_cond();                                   // @Y "n_cond()"
int n_ret();                                    // @Y "n_ret()"
int n_init();                                   // @Y "n_init()"
struct NPoly { virtual ~NPoly(); };
NPoly &n_poly();                                // @Y "n_poly()"
int n_nx();                                     // @N "n_nx()"
constexpr int n_sa() { return 1; }              // @Y "n_sa()"
struct NP { void mf2(); };                      // @Y "NP::mf2()"
template <class T> void n_clean_t(int *) {}     // @Y "n_clean_t(int *)"
template <class T> int n_vt{};                  // @Y "n_vt"
template <class T> struct NQ {
  static int s;                                 // @Y "NQ::s"
  static constexpr int n() { return 2; }        // @Y "NQ::n()"
};
template <class T> int NQ<T>::s;
template <class T> constexpr int n_sz() { return 3; } // @Y "n_sz()"
template <int *> struct NX {};
template <class T> int n_tmpl(T t) {
  n_call();
  void (*a)() = &n_addr;
  int x = n_var + n_const;
  n_write = x;
  int &r = n_ref;
  NS s;
  NT(1);
  NN *p = new NN;
  delete p;
  for (int i : n_rng) x += i;
  NO o = n_o + n_o;
  if (o) x += o.m;
  n_o.mf();
  x += NO::sm;
  int arr[n_bound()];
  int c __attribute__((cleanup(n_cleanup))) = 0;
  NA<n_targ()> na;
  x += [] { return n_lam(); }();
  n_with_dflt();
  try {
    throw NThr();
  } catch (...) {
  }
  n_take_cv(1);
  if constexpr (sizeof(T) > 64) {
    n_disc();
  }
  n_vcall(*(NV *)nullptr);
  x += sizeof(n_sizeof()) + sizeof(decltype(n_decl()));
  static int si = n_static_init();
  x += [] { return n_capture; }();
  x += n_cond() ? 1 : 0;
  int y = n_init();
  (void)typeid(n_poly());
  x += noexcept(n_nx());
  static_assert(n_sa() == 1);
  void (NP::*pm)() = &NP::mf2;
  (void)pm;
  int c2 __attribute__((cleanup(n_clean_t<int>))) = 0;
  NX<&n_vt<int>> nx1;
  NX<&NQ<int>::s> nx2;
  int arr2[n_sz<int>()];
  int arr3[NQ<int>::n()];
  (void)nx1; (void)nx2; (void)arr2; (void)arr3;
  (void)a; (void)r; (void)arr; (void)na; (void)t;
  return x + c + c2 + si + y + n_ret();
}
int g6_instantiated() { return n_tmpl(0); }

//# group recursion
int r_self(int n) { return n ? r_self(n - 1) : 0; } // @Y "r_self(int)"
struct RM { int m(int n) { return n ? m(n - 1) : 0; } }; // @Y "RM::m(int)"
int r_m2(int);                                  // @Y "r_m2(int)"
int r_m1(int n) { return n ? r_m2(n - 1) : 0; } // @Y "r_m1(int)"
int r_m2(int n) { return n ? r_m1(n - 1) : 0; }
int r_never() { return 0; }                     // @N "r_never()"
int r_var = 1;                                  // @N "r_var"
static int r_static() { return 0; }             // @N "r_static()"
inline int r_inline() { return 0; }             // @N "r_inline()"
struct RD { int never() { return 0; } };        // @N "RD::never()"
