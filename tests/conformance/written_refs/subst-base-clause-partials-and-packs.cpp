// [class.derived], [temp.spec.partial], [temp.variadic], spec/ast.md §18.14.11 (WP-4994):
// `SubstKind::BaseClause` keys and caller delegations account for members
// inherited through bases selected via `void_t`/SFINAE partial specializations
// (directly or through an alias template in a base's template arguments, both
// matching and SFINAE-failing) and pack-expansion base arguments / base-specifiers
// (`Y<T...>`, alias packs, NTTP/TTP packs, empty packs, `Bs...`, `Y<Ts, ...>...`).
// Soundness controls verify that an impure constexpr ADL partial specialization
// used in a base or base argument still surfaces `unaccounted-misses=1`.
//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-base-clause-partials-and-packs.refs

template<class...> using void_t = void;

// --- Shape P: base chosen through void_t partial specialization ---
template<class T, class = void> struct AR { using type = T; };
template<class T> struct AR<T, void_t<T &&>> { using type = T &&; };
template<class T> using ar_t = typename AR<T>::type;
template<class T, class U> struct Y { static const bool value = true; };

template<class T> struct DArAlias : Y<T, ar_t<T>> {};
template<class T> struct DArDirect : Y<T, typename AR<T>::type> {};

// Structural partial control (already pure; no BaseClause key required).
template<class T, class = void> struct StructPart { using type = T; };
template<class T> struct StructPart<T *, void> { using type = T; };
template<class T> using sp_t = typename StructPart<T>::type;
template<class T> struct DStructPart : Y<T, sp_t<T>> {};

// Direct and alias-mediated void_t partial specialization with member lookup.
template<class T, class = void>
struct HasM { using type = int; static const bool value = false; };
template<class T>
struct HasM<T, void_t<typename T::m>> { using type = typename T::m; static const bool value = true; };
template<class T> using has_m_t = typename HasM<T>::type;
struct WithM { using m = double; };
struct NoM {};

template<class T> struct DHasMAlias : Y<T, has_m_t<T>> {};
template<class T> struct DHasMDirect : Y<T, typename HasM<T>::type> {};
template<class T> struct DHasMBase : HasM<T> {};

// --- Shape K: pack-expansion base arguments and base-specifiers ---
template<class... Ts> struct YPack { static const bool value = true; };
template<class... Ts> using ypack_t = YPack<Ts...>;
template<class... Ts> struct DPack : YPack<Ts...> {};
template<class... Ts> struct DAliasPack : ypack_t<Ts...> {};
template<class... Ts> struct DPackWrap : DPack<Ts...> {};

// Non-pack control.
template<class T> struct DNonPack : YPack<T, int> {};

// NTTP pack and TTP pack bases.
template<int... Ns> struct YNttp { static const bool value = true; };
template<int... Ns> struct DNttp : YNttp<Ns...> {};
template<class T> struct Box {};
template<template<class> class... TT> struct YTtp { static const bool value = true; };
template<template<class> class... TT> struct DTtp : YTtp<TT...> {};

// Pack-expansion base-specifiers (including combined K + P).
template<class... Bs> struct Multi : Bs... {};
struct TagA { static const bool tag_a = true; };
template<class... Ts> struct KPlusP : Y<Ts, ar_t<Ts>>... {};

// --- Callers reading inherited ::value through DefaultArg keys ---
template<class T, bool = DArAlias<T>::value> struct HArAlias {};
template<class T, bool = DArDirect<T>::value> struct HArDirect {};
template<class T, bool = DStructPart<T>::value> struct HStructPart {};
template<class T, bool = DHasMAlias<T>::value> struct HHasMAlias {};
template<class T, bool = DHasMDirect<T>::value> struct HHasMDirect {};
template<class T, bool = DHasMBase<T>::value> struct HHasMBase {};
template<class T, bool = DPack<T, int>::value> struct HPack {};
template<class T, bool = DAliasPack<T, int>::value> struct HAliasPack {};
template<template<class...> class W, bool = W<>::value> struct HEmptyPack {};
template<class T, bool = DNonPack<T>::value> struct HNonPack {};
template<int N, bool = DNttp<N, 1>::value> struct HNttp {};
template<template<class> class F, bool = DTtp<F, Box>::value> struct HTtp {};
template<class T, bool = Multi<TagA, DAliasPack<T, int>>::value> struct HMulti {};
template<class T, bool = KPlusP<T>::value> struct HKPlusP {};

// --- Soundness controls: impure constexpr ADL partial specialization ---
namespace adl_ns {
struct S {};
constexpr bool check_adl(S) { return true; }
}
template<class T> constexpr bool call_adl(T x) { return check_adl(x); }
template<bool B> struct en_if {};
template<> struct en_if<true> { using type = void; };
template<bool B> using en_if_t = typename en_if<B>::type;

template<class T, class = void>
struct BadP { using type = int; static const bool value = false; };
template<class T>
struct BadP<T, en_if_t<call_adl(T{})>> { using type = double; static const bool value = true; };
template<class T> using bad_p_t = typename BadP<T>::type;

template<class T> struct DBadDirect : BadP<T> {};
template<class T> struct DBadArg : Y<T, typename BadP<T>::type> {};
template<class T> struct DBadAlias : Y<T, bad_p_t<T>> {};
template<class T, bool = DBadDirect<T>::value> struct HBadDirect {};
template<class T, bool = DBadArg<T>::value> struct HBadArg {};
template<class T, bool = DBadAlias<T>::value> struct HBadAlias {};

// Warm instantiations before callers to verify memoized reuse too.
DArAlias<int> warm_ar;
DPack<int, int> warm_pack;
using warm_bad_alias = bad_p_t<adl_ns::S>;

HArAlias<int> h_ar_a1;
HArAlias<void> h_ar_a2;
HArDirect<int> h_ar_d1;
HArDirect<void> h_ar_d2;
HStructPart<int *> h_sp;
HHasMAlias<WithM> h_hm_a1;
HHasMAlias<NoM> h_hm_a2;
HHasMDirect<WithM> h_hm_d1;
HHasMDirect<NoM> h_hm_d2;
HHasMBase<WithM> h_hm_b1;
HHasMBase<NoM> h_hm_b2;
HPack<int> h_pk;
HAliasPack<double> h_apk;
HEmptyPack<DPackWrap> h_epk;
HNonPack<int> h_npk;
HNttp<4> h_nttp;
HTtp<Box> h_ttp;
HMulti<int> h_multi;
HKPlusP<int> h_kp1;
HKPlusP<void> h_kp2;
HBadDirect<adl_ns::S> h_bad_direct;
HBadArg<adl_ns::S> h_bad_arg;
HBadAlias<adl_ns::S> h_bad_alias;
