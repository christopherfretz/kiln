// Deduction from an lvalue qualified with an address space drops the address
// space along with the other top-level qualifiers (WP-3800): auto, template
// argument deduction from a call, generic lambdas, abbreviated function
// templates, range-for, init-captures, CTAD, structured bindings, conversion
// operator templates, and dependent address_space(N). Reference, forwarding
// reference, pointer pointee, and decltype(auto) deduction keep the space.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

#define AS1 __attribute__((address_space(1)))
#define AS2 __attribute__((address_space(2)))

AS1 int g;
const AS1 int cg = 0;
AS1 _Atomic int ga;
const AS1 _Atomic int cga = 0;

// Core auto deduction
auto g1 = g;
static_assert(__is_same(decltype(g1), int));
auto g2 = cg;
static_assert(__is_same(decltype(g2), int));
auto g3 = ga;
static_assert(__is_same(decltype(g3), _Atomic int));
auto g4 = cga;
static_assert(__is_same(decltype(g4), _Atomic int));

// Template argument deduction from a call
template <class T> struct Id { using type = T; };
template <class T> Id<T> ded(T);
static_assert(__is_same(decltype(ded(g))::type, int));
static_assert(__is_same(decltype(ded(cg))::type, int));
static_assert(__is_same(decltype(ded(ga))::type, _Atomic int));
static_assert(__is_same(decltype(ded(cga))::type, _Atomic int));

template <class T> char pick(T);
short pick(...);
static_assert(sizeof(pick(g)) == 1);

// Pointer pattern matching keeps the pointee's address space
auto *pp = &g;
static_assert(__is_same(decltype(pp), AS1 int *));
const auto *cpp = &g;
static_assert(__is_same(decltype(cpp), const AS1 int *));
auto *cpg = &cg;
static_assert(__is_same(decltype(cpg), const AS1 int *));

// Generic lambdas and abbreviated function templates
auto gl = [](auto x) { return x; };
static_assert(__is_same(decltype(gl(g)), int));
auto gl_ref = [](auto &x) -> auto & { return x; };
static_assert(__is_same(decltype(gl_ref(g)), AS1 int &));
auto gl_cref = [](const auto &x) -> const auto & { return x; };
static_assert(__is_same(decltype(gl_cref(g)), const AS1 int &));
auto gl_fref = [](auto &&x) -> decltype(auto) { return (x); };
static_assert(__is_same(decltype(gl_fref(g)), AS1 int &));

auto abbr(auto x) { return x; }
static_assert(__is_same(decltype(abbr(g)), int));
auto &abbr_ref(auto &x) { return x; }
static_assert(__is_same(decltype(abbr_ref(g)), AS1 int &));
const auto &abbr_cref(const auto &x) { return x; }
static_assert(__is_same(decltype(abbr_cref(g)), const AS1 int &));

// Range-for and array decay
AS1 int arr[3];
const AS1 int carr[3] = {1, 2, 3};
int f() { int s = 0; for (auto x : arr) s += x; return s; }
int f_ref() { int s = 0; for (auto &x : arr) s += x; return s; }
int f_cref() { int s = 0; for (const auto &x : arr) s += x; return s; }
auto arr_decay = arr;
static_assert(__is_same(decltype(arr_decay), AS1 int *));
auto carr_decay = carr;
static_assert(__is_same(decltype(carr_decay), const AS1 int *));
static_assert(__is_same(decltype(ded(carr))::type, const AS1 int *));
auto &arr_ref = arr;
static_assert(__is_same(decltype(arr_ref), AS1 int (&)[3]));
const auto &rc_arr = arr;
static_assert(__is_same(decltype(rc_arr), const AS1 int (&)[3]));
auto (*p_arr)[3] = &carr;
static_assert(__is_same(decltype(p_arr), const AS1 int (*)[3]));
const auto (*cp_arr)[3] = &arr;
static_assert(__is_same(decltype(cp_arr), const AS1 int (*)[3]));

// Deduced return type, init-captures, unary +
auto r1() { return g; }
static_assert(__is_same(decltype(r1), int()));
static_assert(__is_same(decltype(r1()), int));
auto lam = [c = g] { static_assert(__is_same(decltype(c), int)); return c; };
static_assert(__is_same(decltype(lam()), int));
auto lam_ref = [&c = g] { static_assert(__is_same(decltype(c), AS1 int &)); return c; };
static_assert(__is_same(decltype(lam_ref()), int));
static_assert(__is_same(decltype(+g), int));

// Reference and forwarding-reference deduction keep the address space
auto &r = g;
static_assert(__is_same(decltype(r), AS1 int &));
const auto &cr = g;
static_assert(__is_same(decltype(cr), const AS1 int &));
auto &&fr = g;
static_assert(__is_same(decltype(fr), AS1 int &));

template <class T> Id<T> ded_ref(T &);
static_assert(__is_same(decltype(ded_ref(g))::type, AS1 int));
static_assert(__is_same(decltype(ded_ref(cg))::type, const AS1 int));
template <class T> Id<T> ded_cref(const T &);
static_assert(__is_same(decltype(ded_cref(g))::type, AS1 int));
static_assert(__is_same(decltype(ded_cref(cg))::type, AS1 int));
template <class T> Id<T> ded_fref(T &&);
static_assert(__is_same(decltype(ded_fref(g))::type, AS1 int &));
static_assert(__is_same(decltype(ded_fref(cg))::type, const AS1 int &));
template <class T> Id<T> ded_ptr(T *);
static_assert(__is_same(decltype(ded_ptr(&g))::type, AS1 int));
template <class T> Id<T> ded_cptr(const T *);
static_assert(__is_same(decltype(ded_cptr(&g))::type, AS1 int));
static_assert(__is_same(decltype(ded_cptr(&cg))::type, AS1 int));
template <class T, T N> T ded_space(int __attribute__((address_space(N))) *);
static_assert(__is_same(decltype(ded_space(&g)), int));
template <class T> Id<T> ded_arr_cref(const T (&)[3]);
static_assert(__is_same(decltype(ded_arr_cref(arr))::type, AS1 int));
template <class T> Id<T> ded_cref_arr(const T &);
static_assert(__is_same(decltype(ded_cref_arr(arr))::type, AS1 int[3]));

// SFINAE through T&&
template <class T, class = decltype(ded(static_cast<T &&>(g)))> char sfinae_fref(T &&);
short sfinae_fref(...);
static_assert(sizeof(sfinae_fref(g)) == 1);

// Dependent address space
template <int N> struct W {
  static auto get() {
    __attribute__((address_space(N))) static int v;
    auto c = v;
    static_assert(__is_same(decltype(c), int));
    auto &rc = v;
    static_assert(__is_same(decltype(rc), __attribute__((address_space(N))) int &));
    const auto &crc = v;
    static_assert(__is_same(decltype(crc), const __attribute__((address_space(N))) int &));
    auto *pc = &v;
    static_assert(__is_same(decltype(pc), __attribute__((address_space(N))) int *));
    return 0;
  }
};
int x = W<1>::get();

// Nested pointer address spaces & typedef sugar
AS1 int * AS2 p;
AS1 int * const AS2 cp = nullptr;
auto q1 = p;
static_assert(__is_same(decltype(q1), AS1 int *));
auto q2 = cp;
static_assert(__is_same(decltype(q2), AS1 int *));
static_assert(__is_same(decltype(ded(p))::type, AS1 int *));
static_assert(__is_same(decltype(ded(cp))::type, AS1 int *));
auto *pp2 = &p;
static_assert(__is_same(decltype(pp2), AS1 int * AS2 *));
auto &rp = p;
static_assert(__is_same(decltype(rp), AS1 int * AS2 &));
const auto &crp = p;
static_assert(__is_same(decltype(crp), AS1 int * const AS2 &));

typedef AS1 int AI;
typedef const AS1 int CAI;
AI tg;
CAI tcg = 0;
auto tg1 = tg;
static_assert(__is_same(decltype(tg1), int));
auto tg2 = tcg;
static_assert(__is_same(decltype(tg2), int));
auto &rtg = tg;
static_assert(__is_same(decltype(rtg), AS1 int &));
const auto &crtg = tg;
static_assert(__is_same(decltype(crtg), const AS1 int &));
auto *ptg = &tg;
static_assert(__is_same(decltype(ptg), AS1 int *));
static_assert(__is_same(decltype(ded(tg))::type, int));
static_assert(__is_same(decltype(ded(tcg))::type, int));

// Written address space on auto
AS1 auto g5 = g;
static_assert(__is_same(decltype(g5), AS1 int));
AS2 auto g6 = g;
static_assert(__is_same(decltype(g6), AS2 int));
const AS2 auto g7 = cg;
static_assert(__is_same(decltype(g7), const AS2 int));
AS1 auto &r5 = g;
static_assert(__is_same(decltype(r5), AS1 int &));
const AS1 auto &cr5 = g;
static_assert(__is_same(decltype(cr5), const AS1 int &));
AS1 auto *p5 = &g;
static_assert(__is_same(decltype(p5), AS1 int *));

// OpenCL address spaces
__attribute__((opencl_global)) int og;
auto og1 = og;
static_assert(__is_same(decltype(og1), int));
auto &rog = og;
static_assert(__is_same(decltype(rog), __attribute__((opencl_global)) int &));
auto *pog = &og;
static_assert(__is_same(decltype(pog), __attribute__((opencl_global)) int *));

// new auto, direct-list-init, condition variables
auto n1 = new auto(g);
static_assert(__is_same(decltype(n1), int *));
auto n2 = new auto(&g);
static_assert(__is_same(decltype(n2), AS1 int **));
auto dl{g};
static_assert(__is_same(decltype(dl), int));
void conds() {
  if (auto x = g) { (void)x; }
  while (auto x = g) { (void)x; break; }
  switch (auto x = g) { default: (void)x; }
}

// decltype(auto) keeps the expression's type
decltype(auto) da1 = g;
static_assert(__is_same(decltype(da1), AS1 int));
decltype(auto) da2 = (g);
static_assert(__is_same(decltype(da2), AS1 int &));
decltype(auto) da3 = +g;
static_assert(__is_same(decltype(da3), int));
decltype(auto) da_fn1() { return g; }
static_assert(__is_same(decltype(da_fn1), AS1 int()));
static_assert(__is_same(decltype(da_fn1()), int));
decltype(auto) da_fn2() { return (g); }
static_assert(__is_same(decltype(da_fn2()), AS1 int &));

// Structured bindings
struct ASPair {
  int a;
  double b;
  ASPair(const AS1 ASPair &o) : a(o.a), b(o.b) {}
};
extern AS1 ASPair gas;
extern AS1 int a2[2];
auto [gx, gy] = a2;
static_assert(__is_same(decltype(gx), AS1 int));
void sb_ok() {
  auto [a, b] = gas;
  static_assert(__is_same(decltype(a), int));
  static_assert(__is_same(decltype(b), double));
  auto &[ra, rb] = gas;
  static_assert(__is_same(decltype(ra), AS1 int));
  static_assert(__is_same(decltype(rb), AS1 double));
  static_assert(__is_same(decltype((ra)), AS1 int &));
  const auto &[cra, crb] = gas;
  static_assert(__is_same(decltype(cra), const AS1 int));
  auto &[rx, ry] = a2;
  static_assert(__is_same(decltype(rx), AS1 int));
  static_assert(__is_same(decltype(ry), AS1 int));
}

// auto NTTPs
template <auto V> struct NTTP { using type = decltype(V); };
static_assert(__is_same(NTTP<&g>::type, AS1 int *));
constexpr AS1 int cxg = 42;
static_assert(__is_same(NTTP<cxg>::type, int));
static_assert(__is_same(NTTP<&cxg>::type, const AS1 int *));

// CTAD
template <class T> struct Box { T v; Box(T x) : v(x) {} };
Box box_g(g);
static_assert(__is_same(decltype(box_g), Box<int>));
Box box_cg(cg);
static_assert(__is_same(decltype(box_cg), Box<int>));
Box box_pg(&g);
static_assert(__is_same(decltype(box_pg), Box<AS1 int *>));
template <class T> struct RefBox { T &v; RefBox(T &x) : v(x) {} };
RefBox rbox_g(g);
static_assert(__is_same(decltype(rbox_g), RefBox<AS1 int>));

// Conversion operator templates
struct Conv {
  template <class T>
  operator T() const {
    static_assert(__is_same(T, int));
    return 0;
  }
};
AS1 int conv_v = Conv{};
