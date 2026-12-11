// A variable's initialization records the variables and cached answers it
// reads, as well as the classes (WP-5058 round 4, spec/ast.md §18.14.11).
// A walk of the concrete initializer charges a read of a variable whose own
// initialization is charged (its bit in `extent_miss`), so a chain of
// namespace-scope variables, a static data member, a reference, a default
// argument, a variable template over the chain, a variable template
// specialization and a class template's static data member (instantiated
// here or earlier) all charge their reader. A `noexcept` operator and a
// lambda charge as they do in a key. A cached satisfaction, atomic
// constraint or alias template substitution answers as it was computed:
// a hit inside a variable's initialization replays what the computation
// read, so a concept-id checked earlier (`static_assert` first) charges
// as one checked here does, whichever of a variable template and a
// namespace-scope variable reads it first, and a key reading it (`KS1`)
// charges as one computing it (`KS2`) does; an atom that reads a charged
// variable charges the satisfaction. The same shapes over a class
// whose base a complete key picked (`D6C`) stay complete.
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
template <class U> struct Wrap { using type = D6; };
template <class U> struct WrapC { using type = D6C; };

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
constexpr bool n10 = noexcept(W<long>());
template <class T> using V10 = IC<int, n10 + 0 * sizeof(T)>;
using v10 = V10<int>;
constexpr int n11 = [] { return m; }();
template <class T> using V11 = IC<int, n11 + 0 * sizeof(T)>;
using v11 = V11<int>;
template <class T> constexpr int fb() { return X(static_cast<T *>(nullptr)).v; }
static_assert(fb<D6>() > 0);
constexpr int n12 = fb<D6>();
template <class T> using V12 = IC<int, n12 + 0 * sizeof(T)>;
using v12 = V12<int>;
template <class U> using SelA = IC<int, X(static_cast<U *>(nullptr)).v>;
using w13 = SelA<D6>;
constexpr int n13 = SelA<D6>::value;
template <class T> using V13 = IC<int, n13 + 0 * sizeof(T)>;
using v13 = V13<int>;

// 2. Clean twins: complete.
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
using cw13 = SelA<D6C>;
constexpr int cn13 = SelA<D6C>::value;
template <class T> using CV13 = IC<int, cn13 + 0 * sizeof(T)>;
using cv13 = CV13<int>;

// 3. Cached satisfaction: warm (checked first) and cold, in both orders.
template <class U> concept Cm = __is_base_of(Meta, U);
static_assert(Cm<D6> || !Cm<D6>);
template <class T> constexpr T s1 = Cm<D6> ? 1 : 2;
template <class T> using S1 = IC<T, s1<T>>;
using q1 = S1<int>;
constexpr int s2 = Cm<D6> ? 1 : 2;
template <class T> using S2 = IC<int, s2 + 0 * sizeof(T)>;
using q2 = S2<int>;
template <class U> concept Cm3 = __is_base_of(Meta, U);
template <class T> constexpr T s3 = Cm3<D6> ? 1 : 2;
template <class T> using S3 = IC<T, s3<T>>;
using q3 = S3<int>;
constexpr int s4 = Cm3<D6> ? 1 : 2;
template <class T> using S4 = IC<int, s4 + 0 * sizeof(T)>;
using q4 = S4<int>;
template <class U> concept Cm5 = __is_base_of(Meta, U);
constexpr int s5 = Cm5<D6> ? 1 : 2;
template <class T> using S5 = IC<int, s5 + 0 * sizeof(T)>;
using q5 = S5<int>;
template <class T> constexpr T s6 = Cm5<D6> ? 1 : 2;
template <class T> using S6 = IC<T, s6<T>>;
using q6 = S6<int>;
// A concept reading a class its arguments do not name, a nested concept
// and an atom shared by two concepts, each checked first.
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
template <class U> concept Cn = Cw<U>;
template <class U> concept C1 = __is_base_of(Meta, U);
template <class U> concept C2 = C1<U> && sizeof(U) > 0;
static_assert(Cw<Wrap<int>> || true);
static_assert(Cn<Wrap<long>> || true);
static_assert(C1<D6> || true);
constexpr int s7 = Cw<Wrap<int>> ? 1 : 2;
template <class T> using S7 = IC<int, s7 + 0 * sizeof(T)>;
using q7 = S7<int>;
constexpr int s8 = Cn<Wrap<long>> ? 1 : 2;
template <class T> using S8 = IC<int, s8 + 0 * sizeof(T)>;
using q8 = S8<int>;
constexpr int s9 = C2<D6> ? 1 : 2;
template <class T> using S9 = IC<int, s9 + 0 * sizeof(T)>;
using q9 = S9<int>;
// A key reading a satisfaction cached before it, and one computed in it.
template <class T> using KS1 = IC<int, Cm<T> ? 1 : 2>;
using ks1 = KS1<D6>;
template <class U> concept Ck = __is_base_of(Meta, U);
template <class T> using KS2 = IC<int, Ck<T> ? 1 : 2>;
using ks2 = KS2<D6>;
// A concept whose atom reads a charged variable, checked first.
template <class U> concept Cv = (m == 1) && sizeof(U) > 0;
static_assert(Cv<int> || true);
constexpr int s10 = Cv<int> ? 1 : 2;
template <class T> using S10 = IC<int, s10 + 0 * sizeof(T)>;
using q10 = S10<int>;

// 4. Clean twins of the cached satisfaction: complete.
static_assert(Cm<D6C> || !Cm<D6C>);
template <class T> constexpr T cs1 = Cm<D6C> ? 1 : 2;
template <class T> using CS1 = IC<T, cs1<T>>;
using cq1 = CS1<int>;
constexpr int cs2 = Cm<D6C> ? 1 : 2;
template <class T> using CS2 = IC<int, cs2 + 0 * sizeof(T)>;
using cq2 = CS2<int>;
using cks1 = KS1<D6C>;
static_assert(Cw<WrapC<int>> || true);
constexpr int cs7 = Cw<WrapC<int>> ? 1 : 2;
template <class T> using CS7 = IC<int, cs7 + 0 * sizeof(T)>;
using cq7 = CS7<int>;
static_assert(C1<D6C> || true);
constexpr int cs9 = C2<D6C> ? 1 : 2;
template <class T> using CS9 = IC<int, cs9 + 0 * sizeof(T)>;
using cq9 = CS9<int>;
template <class U> concept CCv = (cm == 1) && sizeof(U) > 0;
static_assert(CCv<int> || true);
constexpr int cs10 = CCv<int> ? 1 : 2;
template <class T> using CS10 = IC<int, cs10 + 0 * sizeof(T)>;
using cq10 = CS10<int>;
