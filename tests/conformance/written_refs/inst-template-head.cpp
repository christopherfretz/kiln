// Per-specialization entries (spec/ast.md §18.9.2, §18.9.4, WP-3743):
// template-head dependent names (NTTP type, NTTP placeholder
// type-constraint, TTP head NTTP type) and deferred `explicit(expr)`
// specifiers (deduction guide and constructor templates) get `spec=`
// rows: an NTTP placeholder type-constraint matches a type-parameter
// type-constraint's key (`ntf`, `K`, `vk`, like `ctf`, `KC`, `vc`), a
// function template's NTTP type and TTP head are re-keyed to the formed
// specialization (`np<E, nullptr>`, `np_exp<n::S, nullptr>`,
// `ttp_fn<n::S, TtpArg>`), a class or variable template's NTTP type and
// TTP head are keyed by the template (`KN`, `vn`, `TtpHost`), and a
// guide or constructor template's `explicit(expr)` is keyed by the
// specialization (`<deduction guide for DE><n::S>`, `CE<int>::CE<n::S>`).
// Non-dependent forms and SFINAE failures record no `spec=` rows.
//@ written-refs: inst-template-head.refs
//@ std: c++20
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept C = sizeof(U) > 0;
template <class T, C<typename T::X> U = int> int ctf() { return 0; }
int ctf_ = ctf<n::S>();
template <class T, C<typename T::X> auto V = 1> int ntf() { return V; }
int ntf_ = ntf<n::S>();
template <class T> struct DE { T t; };
template <class T> explicit(sizeof(typename T::X) > 0) DE(T) -> DE<T>;
DE de{n::S{}};
enum E { e0 };
int *mk(E);
template <class T, decltype(mk(T{})) *P = nullptr> int np() { return 0; }
int np_ = np<E>();
template <class T, typename T::X *P> int np_exp() { return 0; }
int np_exp_ = np_exp<n::S, nullptr>();
template <auto V> struct Tag {};
template <class T, C<typename T::X> auto V> int ntf_ded(T, Tag<V>) { return V; }
int ntf_ded_ = ntf_ded(n::S{}, Tag<1>{});
template <class T, C<typename T::X> auto V> struct K { static constexpr auto v = V; };
int k_ = K<n::S, 1>::v;
template <class T, typename T::X *P> struct KN { static constexpr auto p = P; };
auto kn_ = KN<n::S, nullptr>::p;
template <class T, C<typename T::X> U> struct KC { using type = U; };
KC<n::S, int>::type kc_ = 0;
template <class T, C<typename T::X> auto V> int vk = V;
int vk_ = vk<n::S, 1>;
template <class T, typename T::X *P> int vn = 0;
int vn_ = vn<n::S, nullptr>;
template <class T, C<typename T::X> U> int vc = 0;
int vc_ = vc<n::S, int>;
template <class T> struct CE { template <class U> explicit(sizeof(typename U::X) > 0) CE(U) {} };
CE<int> ce{n::S{}};
template <n::S::X *P> struct TtpArg {};
template <class T, template <typename T::X *P> class TT> struct TtpHost {};
TtpHost<n::S, TtpArg> th_;
template <class T, template <typename T::X *P> class TT> int ttp_fn() { return 0; }
int ttp_fn_ = ttp_fn<n::S, TtpArg>();
template <class T, C<n::S::X> auto V = 1> int nd_ntf() { return V; }
int nd_ntf_ = nd_ntf<int>();
template <class T, n::S::X *P = nullptr> int nd_np() { return 0; }
int nd_np_ = nd_np<int>();
template <class T> struct ND { T t; };
template <class T> explicit(sizeof(n::S::X) > 0) ND(T) -> ND<T>;
ND nd_de{1};
template <class T, typename T::missing *P = nullptr> int sf_np(int) { return 1; }
template <class T> int sf_np(long) { return 2; }
int sf_np_ = sf_np<n::S>(0);
template <class T> struct SF { T t; SF(T, long) {} };
template <class T> explicit(sizeof(typename T::missing) > 0) SF(T, int) -> SF<T>;
template <class T> SF(T, long) -> SF<T>;
SF sf_de{n::S{}, 0};
