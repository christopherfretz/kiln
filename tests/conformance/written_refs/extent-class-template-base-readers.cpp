// Readers of a class template specialization whose base-specifier choice
// missed, other than member lookup, default arguments, trait operand walks
// and derivation queries (spec/ast.md §18.14.11, WP-5074): sizeof and
// alignof (of the class and of a class holding it), the exception
// specifications of its implicit default, copy and move constructors and
// destructor, aggregate initialization with a base element, static and
// implicit derived-to-base conversions and dynamic_cast in a constant
// expression, class-property traits, and a virtual call through a base in a
// constant expression. Every reader whose value depends on the choice
// charges (`unaccounted=1`), with the class first instantiated under the key
// (`k`), before it (`i`), or the property itself evaluated before the key
// (`w`). The clean twins (`c`, a pure choice) of the class-property traits
// stay complete; the other clean twins charge, since the layout, the
// implicit members' exception specifications and the constant evaluation of
// a class template specialization are not proved part by part.
// GAP (not a base-choice reader): `KAg<Agw<long>>` reads complete
// (`unaccounted=0`) although its value flips: the namespace-scope check
// commits no Satisfaction key and the use under the alias hits the
// satisfaction cache; a member aggregate fails open the same way.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-class-template-base-readers.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T> T &&declval() noexcept;
// Base pairs: the choice `Pick<noexcept(W<T>()), A, B>` is missed (W<long> is
// unkeyed); the clean twin picks with `__is_same(T, long)` (always A).
struct Small { char c; };
struct Big { char c[8]; };
struct alignas(1) Al1 { char c; };
struct alignas(8) Al8 { char c; };
struct NxA { NxA() noexcept; NxA(const NxA &) noexcept; NxA(NxA &&) noexcept; ~NxA() noexcept; };
struct NxB { NxB() noexcept(false); NxB(const NxB &) noexcept(false); NxB(NxB &&) noexcept(false); ~NxB() noexcept(false); };
struct Ag1 { int a; };
struct Ag2 { int a, b; };
struct Root { int v; };
struct RA : Root { constexpr RA() : Root{1} {} };
struct RB : Root { constexpr RB() : Root{2} {} };
struct PRoot { virtual constexpr int f() const { return 0; } virtual constexpr ~PRoot() = default; };
struct PA : PRoot { constexpr int f() const override { return 1; } };
struct PB : PRoot { constexpr int f() const override { return 2; } };
struct Triv {};
struct NTriv { NTriv(); };
struct Emp {};
struct NEmp { int x; };
struct SL { int a; };
struct NSL { int a; private: int b; };


template <class T> using KSz = IC<int, sizeof(T)>;
template <class T> struct Hold { T m; int i; };
template <class T> using KSzH = IC<int, sizeof(Hold<T>)>;
struct HoldNT;
template <class T> using KAl = IC<int, alignof(T)>;
template <class T> using KNxDef = IC<bool, noexcept(T())>;
template <class T> using KNxCopy = IC<bool, noexcept(T(declval<const T &>()))>;
template <class T> using KNxMove = IC<bool, noexcept(T(declval<T &&>()))>;
template <class T> using KNxDtor = IC<bool, noexcept(declval<T &>().~T())>;
template <class T> concept KAgg = requires { T{{1, 2}, 3}; };
template <class T> using KAg = IC<bool, KAgg<T>>;
template <class T> using KAgV = IC<int, T{{1, 2}, 3}.x>;
template <class T> constexpr int via_static(const T &t) { return static_cast<const Root &>(t).v; }
template <class T> constexpr int via_implicit(const T &t) { const Root *p = &t; return p->v; }
template <class T> using KCsS = IC<int, via_static(T{})>;
template <class T> using KCsI = IC<int, via_implicit(T{})>;
template <class T> constexpr bool is_pa(const T &t) { return dynamic_cast<const PA *>(static_cast<const PRoot *>(&t)) != nullptr; }
template <class T> using KDc = IC<bool, is_pa(T{})>;
template <class T> constexpr int vcall(const T &t) { const PRoot &r = t; return r.f(); }
template <class T> using KVc = IC<int, vcall(T{})>;
template <class T> using KTrC = IC<bool, __is_trivially_constructible(T)>;
template <class T> using KTrCp = IC<bool, __is_trivially_copyable(T)>;
template <class T> using KEm = IC<bool, __is_empty(T)>;
template <class T> using KSl = IC<bool, __is_standard_layout(T)>;

template <class T> struct Szk : Pick<noexcept(W<T>()), Small, Big>::type {};
using u_Szk_0 = KSz<Szk<long>>;
using u_Szk_1 = KSzH<Szk<long>>;
template <class T> struct Szi : Pick<noexcept(W<T>()), Small, Big>::type {};
static_assert(sizeof(Szi<long>) > 0);
using u_Szi_0 = KSz<Szi<long>>;
using u_Szi_1 = KSzH<Szi<long>>;
template <class T> struct Szw : Pick<noexcept(W<T>()), Small, Big>::type {};
static_assert((sizeof(Szw<long>)) || true);
static_assert((sizeof(Hold<Szw<long>>)) || true);
using u_Szw_0 = KSz<Szw<long>>;
using u_Szw_1 = KSzH<Szw<long>>;
template <class T> struct Szc : Pick<__is_same(T, long), Small, Big>::type {};
using u_Szc_0 = KSz<Szc<long>>;
using u_Szc_1 = KSzH<Szc<long>>;
template <class T> struct Alk : Pick<noexcept(W<T>()), Al1, Al8>::type {};
using u_Alk_0 = KAl<Alk<long>>;
template <class T> struct Ali : Pick<noexcept(W<T>()), Al1, Al8>::type {};
static_assert(sizeof(Ali<long>) > 0);
using u_Ali_0 = KAl<Ali<long>>;
template <class T> struct Alw : Pick<noexcept(W<T>()), Al1, Al8>::type {};
static_assert((alignof(Alw<long>)) || true);
using u_Alw_0 = KAl<Alw<long>>;
template <class T> struct Alc : Pick<__is_same(T, long), Al1, Al8>::type {};
using u_Alc_0 = KAl<Alc<long>>;
template <class T> struct Nxk : Pick<noexcept(W<T>()), NxA, NxB>::type {};
using u_Nxk_0 = KNxDef<Nxk<long>>;
using u_Nxk_1 = KNxCopy<Nxk<long>>;
using u_Nxk_2 = KNxMove<Nxk<long>>;
using u_Nxk_3 = KNxDtor<Nxk<long>>;
template <class T> struct Nxi : Pick<noexcept(W<T>()), NxA, NxB>::type {};
static_assert(sizeof(Nxi<long>) > 0);
using u_Nxi_0 = KNxDef<Nxi<long>>;
using u_Nxi_1 = KNxCopy<Nxi<long>>;
using u_Nxi_2 = KNxMove<Nxi<long>>;
using u_Nxi_3 = KNxDtor<Nxi<long>>;
template <class T> struct Nxw : Pick<noexcept(W<T>()), NxA, NxB>::type {};
static_assert((noexcept(Nxw<long>())) || true);
static_assert((noexcept(Nxw<long>(declval<const Nxw<long> &>()))) || true);
static_assert((noexcept(Nxw<long>(declval<Nxw<long> &&>()))) || true);
static_assert((noexcept(declval<Nxw<long> &>().~Nxw())) || true);
using u_Nxw_0 = KNxDef<Nxw<long>>;
using u_Nxw_1 = KNxCopy<Nxw<long>>;
using u_Nxw_2 = KNxMove<Nxw<long>>;
using u_Nxw_3 = KNxDtor<Nxw<long>>;
template <class T> struct Nxc : Pick<__is_same(T, long), NxA, NxB>::type {};
using u_Nxc_0 = KNxDef<Nxc<long>>;
using u_Nxc_1 = KNxCopy<Nxc<long>>;
using u_Nxc_2 = KNxMove<Nxc<long>>;
using u_Nxc_3 = KNxDtor<Nxc<long>>;
template <class T> struct Agk : Pick<noexcept(W<T>()), Ag2, Ag1>::type { int x; };
using u_Agk_0 = KAg<Agk<long>>;
template <class T> struct Agi : Pick<noexcept(W<T>()), Ag2, Ag1>::type { int x; };
static_assert(sizeof(Agi<long>) > 0);
using u_Agi_0 = KAg<Agi<long>>;
template <class T> struct Agw : Pick<noexcept(W<T>()), Ag2, Ag1>::type { int x; };
static_assert((KAgg<Agw<long>>) || true);
using u_Agw_0 = KAg<Agw<long>>;
template <class T> struct Agc : Pick<__is_same(T, long), Ag2, Ag1>::type { int x; };
using u_Agc_0 = KAg<Agc<long>>;
template <class T> struct Csk : Pick<noexcept(W<T>()), RA, RB>::type {};
using u_Csk_0 = KCsS<Csk<long>>;
using u_Csk_1 = KCsI<Csk<long>>;
template <class T> struct Csi : Pick<noexcept(W<T>()), RA, RB>::type {};
static_assert(sizeof(Csi<long>) > 0);
using u_Csi_0 = KCsS<Csi<long>>;
using u_Csi_1 = KCsI<Csi<long>>;
template <class T> struct Csw : Pick<noexcept(W<T>()), RA, RB>::type {};
static_assert((via_static(Csw<long>{})) || true);
static_assert((via_implicit(Csw<long>{})) || true);
using u_Csw_0 = KCsS<Csw<long>>;
using u_Csw_1 = KCsI<Csw<long>>;
template <class T> struct Csc : Pick<__is_same(T, long), RA, RB>::type {};
using u_Csc_0 = KCsS<Csc<long>>;
using u_Csc_1 = KCsI<Csc<long>>;
template <class T> struct Dck : Pick<noexcept(W<T>()), PA, PB>::type {};
using u_Dck_0 = KDc<Dck<long>>;
template <class T> struct Dci : Pick<noexcept(W<T>()), PA, PB>::type {};
static_assert(sizeof(Dci<long>) > 0);
using u_Dci_0 = KDc<Dci<long>>;
template <class T> struct Dcw : Pick<noexcept(W<T>()), PA, PB>::type {};
static_assert((is_pa(Dcw<long>{})) || true);
using u_Dcw_0 = KDc<Dcw<long>>;
template <class T> struct Dcc : Pick<__is_same(T, long), PA, PB>::type {};
using u_Dcc_0 = KDc<Dcc<long>>;
template <class T> struct Vck : Pick<noexcept(W<T>()), PA, PB>::type {};
using u_Vck_0 = KVc<Vck<long>>;
template <class T> struct Vci : Pick<noexcept(W<T>()), PA, PB>::type {};
static_assert(sizeof(Vci<long>) > 0);
using u_Vci_0 = KVc<Vci<long>>;
template <class T> struct Vcw : Pick<noexcept(W<T>()), PA, PB>::type {};
static_assert((vcall(Vcw<long>{})) || true);
using u_Vcw_0 = KVc<Vcw<long>>;
template <class T> struct Vcc : Pick<__is_same(T, long), PA, PB>::type {};
using u_Vcc_0 = KVc<Vcc<long>>;
template <class T> struct Trk : Pick<noexcept(W<T>()), Triv, NTriv>::type {};
using u_Trk_0 = KTrC<Trk<long>>;
using u_Trk_1 = KTrCp<Trk<long>>;
template <class T> struct Tri : Pick<noexcept(W<T>()), Triv, NTriv>::type {};
static_assert(sizeof(Tri<long>) > 0);
using u_Tri_0 = KTrC<Tri<long>>;
using u_Tri_1 = KTrCp<Tri<long>>;
template <class T> struct Trw : Pick<noexcept(W<T>()), Triv, NTriv>::type {};
static_assert((__is_trivially_constructible(Trw<long>)) || true);
static_assert((__is_trivially_copyable(Trw<long>)) || true);
using u_Trw_0 = KTrC<Trw<long>>;
using u_Trw_1 = KTrCp<Trw<long>>;
template <class T> struct Trc : Pick<__is_same(T, long), Triv, NTriv>::type {};
using u_Trc_0 = KTrC<Trc<long>>;
using u_Trc_1 = KTrCp<Trc<long>>;
template <class T> struct Emk : Pick<noexcept(W<T>()), Emp, NEmp>::type {};
using u_Emk_0 = KEm<Emk<long>>;
template <class T> struct Emi : Pick<noexcept(W<T>()), Emp, NEmp>::type {};
static_assert(sizeof(Emi<long>) > 0);
using u_Emi_0 = KEm<Emi<long>>;
template <class T> struct Emw : Pick<noexcept(W<T>()), Emp, NEmp>::type {};
static_assert((__is_empty(Emw<long>)) || true);
using u_Emw_0 = KEm<Emw<long>>;
template <class T> struct Emc : Pick<__is_same(T, long), Emp, NEmp>::type {};
using u_Emc_0 = KEm<Emc<long>>;
template <class T> struct Slk : Pick<noexcept(W<T>()), SL, NSL>::type {};
using u_Slk_0 = KSl<Slk<long>>;
template <class T> struct Sli : Pick<noexcept(W<T>()), SL, NSL>::type {};
static_assert(sizeof(Sli<long>) > 0);
using u_Sli_0 = KSl<Sli<long>>;
template <class T> struct Slw : Pick<noexcept(W<T>()), SL, NSL>::type {};
static_assert((__is_standard_layout(Slw<long>)) || true);
using u_Slw_0 = KSl<Slw<long>>;
template <class T> struct Slc : Pick<__is_same(T, long), SL, NSL>::type {};
using u_Slc_0 = KSl<Slc<long>>;

struct HSz { Szi<long> m; };
struct HSzC { Szc<long> m; };
using u_HSz_0 = KSz<HSz>;
using u_HSz_1 = KAl<HSz>;
using u_HSzC_0 = KSz<HSzC>;
struct HNx { Nxi<long> m; };
struct HNxC { Nxc<long> m; };
using u_HNx_0 = KNxDef<HNx>;
using u_HNx_1 = KNxCopy<HNx>;
using u_HNx_2 = KNxMove<HNx>;
using u_HNx_3 = KNxDtor<HNx>;
using u_HNxC_0 = KNxDef<HNxC>;
struct DEm : Emi<long> {};
struct DEmC : Emc<long> {};
using u_DEm_0 = KEm<DEm>;
using u_DEmC_0 = KEm<DEmC>;
struct DCs : Csi<long> {};
struct DCsC : Csc<long> {};
using u_DCs_0 = KCsS<DCs>;
using u_DCsC_0 = KCsS<DCsC>;
struct DVc : Vci<long> {};
using u_DVc_0 = KVc<DVc>;


// The values clang 19 and 22 give; `L` is true in the twin whose `W` is over
// `sizeof(long)` (the missed choice then picks the first base).
constexpr bool L = false;
static_assert(u_Szk_0::value == (L ? 1 : 8));
static_assert(u_Szk_1::value == (L ? 8 : 12));
static_assert(u_Szi_0::value == (L ? 1 : 8));
static_assert(u_Szi_1::value == (L ? 8 : 12));
static_assert(u_Szw_0::value == (L ? 1 : 8));
static_assert(u_Szw_1::value == (L ? 8 : 12));
static_assert(u_Szc_0::value == 1);
static_assert(u_Szc_1::value == 8);
static_assert(u_Alk_0::value == (L ? 1 : 8));
static_assert(u_Ali_0::value == (L ? 1 : 8));
static_assert(u_Alw_0::value == (L ? 1 : 8));
static_assert(u_Alc_0::value == 1);
static_assert(u_Nxk_0::value == (L ? 1 : 0));
static_assert(u_Nxk_1::value == (L ? 1 : 0));
static_assert(u_Nxk_2::value == (L ? 1 : 0));
static_assert(u_Nxk_3::value == (L ? 1 : 0));
static_assert(u_Nxi_0::value == (L ? 1 : 0));
static_assert(u_Nxi_1::value == (L ? 1 : 0));
static_assert(u_Nxi_2::value == (L ? 1 : 0));
static_assert(u_Nxi_3::value == (L ? 1 : 0));
static_assert(u_Nxw_0::value == (L ? 1 : 0));
static_assert(u_Nxw_1::value == (L ? 1 : 0));
static_assert(u_Nxw_2::value == (L ? 1 : 0));
static_assert(u_Nxw_3::value == (L ? 1 : 0));
static_assert(u_Nxc_0::value == 1);
static_assert(u_Nxc_1::value == 1);
static_assert(u_Nxc_2::value == 1);
static_assert(u_Nxc_3::value == 1);
static_assert(u_Agk_0::value == (L ? 1 : 0));
static_assert(u_Agi_0::value == (L ? 1 : 0));
static_assert(u_Agw_0::value == (L ? 1 : 0));
static_assert(u_Agc_0::value == 1);
static_assert(u_Csk_0::value == (L ? 1 : 2));
static_assert(u_Csk_1::value == (L ? 1 : 2));
static_assert(u_Csi_0::value == (L ? 1 : 2));
static_assert(u_Csi_1::value == (L ? 1 : 2));
static_assert(u_Csw_0::value == (L ? 1 : 2));
static_assert(u_Csw_1::value == (L ? 1 : 2));
static_assert(u_Csc_0::value == 1);
static_assert(u_Csc_1::value == 1);
static_assert(u_Dck_0::value == (L ? 1 : 0));
static_assert(u_Dci_0::value == (L ? 1 : 0));
static_assert(u_Dcw_0::value == (L ? 1 : 0));
static_assert(u_Dcc_0::value == 1);
static_assert(u_Vck_0::value == (L ? 1 : 2));
static_assert(u_Vci_0::value == (L ? 1 : 2));
static_assert(u_Vcw_0::value == (L ? 1 : 2));
static_assert(u_Vcc_0::value == 1);
static_assert(u_Trk_0::value == (L ? 1 : 0));
static_assert(u_Trk_1::value == 1);
static_assert(u_Tri_0::value == (L ? 1 : 0));
static_assert(u_Tri_1::value == 1);
static_assert(u_Trw_0::value == (L ? 1 : 0));
static_assert(u_Trw_1::value == 1);
static_assert(u_Trc_0::value == 1);
static_assert(u_Trc_1::value == 1);
static_assert(u_Emk_0::value == (L ? 1 : 0));
static_assert(u_Emi_0::value == (L ? 1 : 0));
static_assert(u_Emw_0::value == (L ? 1 : 0));
static_assert(u_Emc_0::value == 1);
static_assert(u_Slk_0::value == (L ? 1 : 0));
static_assert(u_Sli_0::value == (L ? 1 : 0));
static_assert(u_Slw_0::value == (L ? 1 : 0));
static_assert(u_Slc_0::value == 1);
static_assert(u_HSz_0::value == (L ? 1 : 8));
static_assert(u_HSz_1::value == 1);
static_assert(u_HSzC_0::value == 1);
static_assert(u_HNx_0::value == (L ? 1 : 0));
static_assert(u_HNx_1::value == (L ? 1 : 0));
static_assert(u_HNx_2::value == (L ? 1 : 0));
static_assert(u_HNx_3::value == (L ? 1 : 0));
static_assert(u_HNxC_0::value == 1);
static_assert(u_DEm_0::value == (L ? 1 : 0));
static_assert(u_DEmC_0::value == 1);
static_assert(u_DCs_0::value == (L ? 1 : 2));
static_assert(u_DCsC_0::value == 1);
static_assert(u_DVc_0::value == (L ? 1 : 2));
