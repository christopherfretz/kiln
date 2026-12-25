// A variable's initialization charges for the variables it reads
// (WP-5058 round 4, spec/ast.md §18.14.11). When its read scope closes, a
// walk of the concrete initializer charges the variable for a read of a
// variable carrying a bit in `extent_miss` (its own, its pattern's or that
// of what it was instantiated from), whatever the reader's dependence. So a
// chain of namespace-scope variables, a static data member, a variable
// template over the chain, a variable template specialization, a class
// template's static data member (instantiated here or earlier), a
// reference, an aggregate and a default argument all charge their reader.
// The same shapes over a class whose base a complete key picked (`D6C`)
// stay complete. A satisfaction answered from the cache (`C1`) and a local
// variable of a non-template constexpr function's body (`B14`) charge
// through the namespace-scope declaration extents (WP-5062), and a class
// template's non-type default template argument (`D16`) through the
// template's head bit (WP-5106).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-chains.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
// `TrB<long>` reads an unkeyed `noexcept` (`extent_miss`), `TrBC` is clean.
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
struct D6 : TrB<long>::type {};
struct D6C : TrBC<long>::type {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct SC { constexpr operator D6C *() const { return nullptr; } };
struct X {
  int v;
  constexpr X(Meta *) : v(1) {}
  constexpr X(Other *) : v(2) {}
};
struct Ag { int a; };

// 1. Variable chains: the reader charges.
constexpr int m = X(S{}).v;
constexpr int n1 = m;
template <class T> using V1 = IC<int, n1 + 0 * sizeof(T)>;
using v1 = V1<int>;
struct K2 { static constexpr int k = m; };
template <class T> using V2 = IC<int, K2::k + 0 * sizeof(T)>;
using v2 = V2<int>;
template <class T> constexpr T x3 = n1;
template <class T> using V3 = IC<T, x3<T>>;
using v3 = V3<int>;
template <class T> constexpr int mt = X(S{}).v;
constexpr int n4 = mt<int>;
template <class T> using V4 = IC<int, n4 + 0 * sizeof(T)>;
using v4 = V4<int>;
template <class C> struct Sel { static constexpr int value = X(static_cast<C *>(nullptr)).v; };
constexpr int n5 = Sel<D6>::value;
template <class T> using V5 = IC<int, n5 + 0 * sizeof(T)>;
using v5 = V5<int>;
template <class C> struct Sel2 { static constexpr int value = X(static_cast<C *>(nullptr)).v; };
static_assert(Sel2<D6>::value > 0);
constexpr int n6 = Sel2<D6>::value;
template <class T> using V6 = IC<int, n6 + 0 * sizeof(T)>;
using v6 = V6<int>;
template <class T> constexpr int md = X(static_cast<T *>(nullptr)).v;
static_assert(md<D6> > 0);
constexpr int n7 = md<D6>;
template <class T> using V7 = IC<int, n7 + 0 * sizeof(T)>;
using v7 = V7<int>;
constexpr const int &r8 = m;
constexpr int n8 = r8;
template <class T> using V8 = IC<int, n8 + 0 * sizeof(T)>;
using v8 = V8<int>;
constexpr int fd(int a = m) { return a; }
constexpr int n9 = fd();
template <class T> using V9 = IC<int, n9 + 0 * sizeof(T)>;
using v9 = V9<int>;
constexpr Ag g14{m};
template <class T> using V14 = IC<int, g14.a + 0 * sizeof(T)>;
using v14 = V14<int>;

// 2. Clean twins: complete, but for the reads over `D6C` of a class
// template's static data member or a variable template (`cv5`-`cv7`),
// which the namespace-scope declaration's constant-evaluation walk charges
// (conservative, WP-5062).
constexpr int cm = X(SC{}).v;
constexpr int cn1 = cm;
template <class T> using CV1 = IC<int, cn1 + 0 * sizeof(T)>;
using cv1 = CV1<int>;
struct CK2 { static constexpr int k = cm; };
template <class T> using CV2 = IC<int, CK2::k + 0 * sizeof(T)>;
using cv2 = CV2<int>;
template <class T> constexpr T cx3 = cn1;
template <class T> using CV3 = IC<T, cx3<T>>;
using cv3 = CV3<int>;
template <class T> constexpr int cmt = X(SC{}).v;
constexpr int cn4 = cmt<int>;
template <class T> using CV4 = IC<int, cn4 + 0 * sizeof(T)>;
using cv4 = CV4<int>;
constexpr int cn5 = Sel<D6C>::value;
template <class T> using CV5 = IC<int, cn5 + 0 * sizeof(T)>;
using cv5 = CV5<int>;
static_assert(Sel2<D6C>::value > 0);
constexpr int cn6 = Sel2<D6C>::value;
template <class T> using CV6 = IC<int, cn6 + 0 * sizeof(T)>;
using cv6 = CV6<int>;
static_assert(md<D6C> > 0);
constexpr int cn7 = md<D6C>;
template <class T> using CV7 = IC<int, cn7 + 0 * sizeof(T)>;
using cv7 = CV7<int>;
constexpr const int &cr8 = cm;
constexpr int cn8 = cr8;
template <class T> using CV8 = IC<int, cn8 + 0 * sizeof(T)>;
using cv8 = CV8<int>;
constexpr int cfd(int a = cm) { return a; }
constexpr int cn9 = cfd();
template <class T> using CV9 = IC<int, cn9 + 0 * sizeof(T)>;
using cv9 = CV9<int>;
constexpr Ag cg14{cm};
template <class T> using CV14 = IC<int, cg14.a + 0 * sizeof(T)>;
using cv14 = CV14<int>;

// 3. Former gaps, held by the namespace-scope declaration extents (WP-5062):
// a satisfaction answered from the cache (`c1`; the class stays order-
// dependent where no extent holds the first check) and a local variable of
// a non-template constexpr function (`b14`); and, through the template's
// head bit (WP-5106), a class template's non-type default template argument
// (`d16`).
// `v1` checks `Cm<D6>` first.
template <class U> concept Cm = requires(U *p) { X(p).v; } && X((U *)nullptr).v == 1;
template <class T> constexpr T cv1v = Cm<D6> ? 1 : 2;
template <class T> constexpr T cv2v = Cm<D6> ? 1 : 2;
static_assert(cv1v<int> > 0);
template <class T> using C1 = IC<T, cv2v<T>>;
using c1 = C1<int>;
// A class template's non-type default template argument.
template <class T, int N = X(S{}).v> struct K27 { static constexpr int k = N; };
template <class T> using D16 = IC<int, K27<T>::k>;
using d16 = D16<int>;
// A local variable of a non-template constexpr function's body.
constexpr int fl() {
  constexpr int loc = X(S{}).v;
  return loc;
}
template <class T> using B14 = IC<int, fl() + 0 * sizeof(T)>;
using b14 = B14<int>;

// 4. A variable of dependent type (a variable template of type `T`, a class
// template's static data member of type `T`), whose value the static proof
// stands for, charges for a `noexcept` operator that is not value-dependent
// and for a call of a function instantiated from a pattern whose constexpr
// body no complete key accounts for (failing closed, WP-5058 r5).
template <class T> constexpr T vn = noexcept(W<long>()) ? 1 : 2;
template <class T> using N1 = IC<T, vn<T>>;
using n1v = N1<int>;
template <class T> struct Pn2 { static constexpr T vv = noexcept(W<long>()) ? 1 : 2; };
template <class T> using N2 = IC<int, Pn2<T>::vv>;
using n2v = N2<int>;
template <class U> constexpr int gm() { return m + 0 * sizeof(U); }
template <class T> constexpr T vg = gm<int>();
template <class T> using N3 = IC<T, vg<T>>;
using n3v = N3<int>;
template <class T> struct Pg { static constexpr T k = gm<long>(); };
template <class T> using N4 = IC<int, Pg<T>::k>;
using n4v = N4<int>;
// Their twins over a non-template `WN` and `cm`, whose `noexcept` and body
// read nothing missed, charge too (conservative, `o` rows): the rule does
// not prove an exception specification or a body.
struct WN { WN() noexcept; };
template <class T> constexpr T cvn = noexcept(WN()) ? 1 : 2;
template <class T> using CN1 = IC<T, cvn<T>>;
using cn1v = CN1<int>;
template <class T> struct CPn2 { static constexpr T vv = noexcept(WN()) ? 1 : 2; };
template <class T> using CN2 = IC<int, CPn2<T>::vv>;
using cn2v = CN2<int>;
template <class U> constexpr int gc() { return cm + 0 * sizeof(U); }
template <class T> constexpr T cvg = gc<int>();
template <class T> using CN3 = IC<T, cvg<T>>;
using cn3v = CN3<int>;
template <class T> struct CPg { static constexpr T k = gc<long>(); };
template <class T> using CN4 = IC<int, CPg<T>::k>;
using cn4v = CN4<int>;

// 5. A concept-id's satisfaction in a variable's initialization charges
// whether the satisfaction is computed there or answered from the cache:
// checked first by a `static_assert` (`SA1`), computed by the variable
// (`SA2`), checked first by a variable template and then answered for a
// namespace-scope variable (`SA3`, `SA4`). The namespace-scope declaration
// extents (WP-5062) hold the first checks. The twins over `D6C`, whose base
// is made from a template, are counted by the concept itself (WP-5645).
template <class U> concept Cw = __is_base_of(Meta, U);
static_assert(Cw<D6> || !Cw<D6>);
template <class T> constexpr T sw = Cw<D6> ? 1 : 2;
template <class T> using SA1 = IC<T, sw<T>>;
using sa1 = SA1<int>;
template <class U> concept Cc = __is_base_of(Meta, U);
template <class T> constexpr T sc = Cc<D6> ? 1 : 2;
template <class T> using SA2 = IC<T, sc<T>>;
using sa2 = SA2<int>;
template <class U> concept Co = __is_base_of(Meta, U);
template <class T> constexpr T so = Co<D6> ? 1 : 2;
template <class T> using SA3 = IC<T, so<T>>;
using sa3 = SA3<int>;
constexpr int sn = Co<D6> ? 1 : 2;
template <class T> using SA4 = IC<int, sn + 0 * sizeof(T)>;
using sa4 = SA4<int>;
template <class U> concept Ck = __is_base_of(Meta, U);
static_assert(Ck<D6C> || !Ck<D6C>);
template <class T> constexpr T csw = Ck<D6C> ? 1 : 2;
template <class T> using CSA1 = IC<T, csw<T>>;
using csa1 = CSA1<int>;
template <class U> concept Ckc = __is_base_of(Meta, U);
template <class T> constexpr T csc = Ckc<D6C> ? 1 : 2;
template <class T> using CSA2 = IC<T, csc<T>>;
using csa2 = CSA2<int>;
template <class U> concept Cko = __is_base_of(Meta, U);
template <class T> constexpr T cso = Cko<D6C> ? 1 : 2;
template <class T> using CSA3 = IC<T, cso<T>>;
using csa3 = CSA3<int>;
constexpr int csn = Cko<D6C> ? 1 : 2;
template <class T> using CSA4 = IC<int, csn + 0 * sizeof(T)>;
using csa4 = CSA4<int>;

// 6. The same rule for a constexpr function instantiated from a pattern
// whose body needs no dependent lookup (WP-5058 r6): a function template
// specialization (`F1`), a static member function (`F2`) and a constructor
// (`F3`) of a class template specialization, and a class template's static
// data member of type `T` calling the first (`F4`). Their twins over `cm`
// charge too (conservative, `o` rows).
template <class U> constexpr int gp() { return m; }
template <class U> struct Qp { static constexpr int f() { return m; } };
template <class U> struct Yp { int v; constexpr Yp() : v(m) {} };
template <class T> constexpr T fw = gp<int>();
template <class T> using F1 = IC<T, fw<T>>;
using f1v = F1<int>;
template <class T> constexpr T fw1 = Qp<int>::f();
template <class T> using F2 = IC<T, fw1<T>>;
using f2v = F2<int>;
template <class T> constexpr T fw2 = Yp<int>().v;
template <class T> using F3 = IC<T, fw2<T>>;
using f3v = F3<int>;
template <class T> struct Fp { static constexpr T k = gp<long>(); };
template <class T> using F4 = IC<int, Fp<T>::k>;
using f4v = F4<int>;
template <class U> constexpr int gpc() { return cm; }
template <class U> struct Qpc { static constexpr int f() { return cm; } };
template <class U> struct Ypc { int v; constexpr Ypc() : v(cm) {} };
template <class T> constexpr T cfw = gpc<int>();
template <class T> using CF1 = IC<T, cfw<T>>;
using cf1v = CF1<int>;
template <class T> constexpr T cfw1 = Qpc<int>::f();
template <class T> using CF2 = IC<T, cfw1<T>>;
using cf2v = CF2<int>;
template <class T> constexpr T cfw2 = Ypc<int>().v;
template <class T> using CF3 = IC<T, cfw2<T>>;
using cf3v = CF3<int>;
template <class T> struct CFp { static constexpr T k = gpc<long>(); };
template <class T> using CF4 = IC<int, CFp<T>::k>;
using cf4v = CF4<int>;
