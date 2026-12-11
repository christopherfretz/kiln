// A variable's initialization charges for the variables it reads
// (WP-5058 round 4, spec/ast.md §18.14.11). When its read scope closes, a
// walk of the concrete initializer charges the variable for a read of a
// variable carrying a bit in `extent_miss` (its own, its pattern's or that
// of what it was instantiated from), whatever the reader's dependence. So a
// chain of namespace-scope variables, a static data member, a variable
// template over the chain, a variable template specialization, a class
// template's static data member (instantiated here or earlier), a
// reference, an aggregate and a default argument all charge their reader,
// as do a `noexcept` operator, a lambda and a call of a function template
// specialization whose body no complete key accounts for.
// The same shapes over a class whose base a complete key picked (`D6C`)
// stay complete. Known gaps (`unaccounted=0` while the value flips): a
// satisfaction answered from the cache charges no reader, on any holder,
// so the account is order-dependent (`C1`); a class template's non-type
// default template argument (`D16`); a local variable of a non-template
// constexpr function's body (`B14`).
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
constexpr Ag cg14{cm};
template <class T> using CV14 = IC<int, cg14.a + 0 * sizeof(T)>;
using cv14 = CV14<int>;

// 3. Known gaps (`unaccounted=0` while the value flips).
// A satisfaction answered from the cache charges no reader, on any holder;
// order-dependent: `v1` checks `Cm<D6>` first.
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
