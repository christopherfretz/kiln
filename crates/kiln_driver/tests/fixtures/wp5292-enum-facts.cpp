// WP-5292: completeness and unevaluated comparisons of a complete enum
// establish validity, while value-dependent readers observe its representation.
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(SZ)); };
template <bool B, class A, class C> struct Pick { using type = A; };
template <class A, class C> struct Pick<false, A, C> { using type = C; };

enum E9 : Pick<noexcept(W<long>()), char, int>::type {};
enum CE9 : int {};
enum EP : Pick<noexcept(W<long>()), short, long long>::type {};
enum CEP : short {};
template <class U> U &&dv() noexcept;

template <class U, class = void> struct HasSz { static constexpr bool value = false; };
template <class U> struct HasSz<U, decltype(void(sizeof(U)))> { static constexpr bool value = true; };
template <class U, class = void> struct HasAlign { static constexpr bool value = false; };
template <class U> struct HasAlign<U, decltype(void(alignof(U)))> { static constexpr bool value = true; };

template <class U> using K4 = IC<bool, HasSz<U>::value>;
template <class U> using AX = IC<bool, HasAlign<U>::value>;
template <class U> using EQd = IC<bool, __is_same(decltype(dv<U>() == dv<U>()), bool)>;
template <class U> using LTd = IC<bool, __is_same(decltype(dv<U>() < dv<U>()), bool)>;
using k4 = K4<E9>;
using ck4 = K4<CE9>;
using ax = AX<E9>;
using cax = AX<CE9>;
using eqd = EQd<E9>;
using ceqd = EQd<CE9>;
using ltd = LTd<E9>;
using cltd = LTd<CE9>;
static_assert(k4::value && ck4::value && ax::value && cax::value);
static_assert(eqd::value && ceqd::value && ltd::value && cltd::value);

template <class U> using Size = IC<decltype(sizeof(0)), sizeof(U)>;
template <class U> using Alignment = IC<decltype(alignof(int)), alignof(U)>;
template <class U> using Add = decltype(dv<U>() + 0);
template <class U, class = void> struct BitCastable { static constexpr bool value = false; };
template <class U> struct BitCastable<U, decltype(void(__builtin_bit_cast(U, int{})))> {
    static constexpr bool value = true;
};
template <class U> using BC = IC<bool, BitCastable<U>::value>;
template <class U> using ValueCmp = IC<bool, U{} == U{}>;
template <class U> using NestedCmp = decltype(IC<bool, U{} == U{}>{});
template <class U> concept NestedReq = requires { requires (U{} == U{}); };
template <class U> using ReqCmp = IC<bool, NestedReq<U>>;
using size = Size<E9>;
using csize = Size<CE9>;
using al = Alignment<E9>;
using cal = Alignment<CE9>;
using add = Add<EP>;
using cadd = Add<CEP>;
using bc = BC<E9>;
using cbc = BC<CE9>;
using value_cmp = ValueCmp<EP>;
using cvalue_cmp = ValueCmp<CEP>;
using nested_cmp = NestedCmp<EP>;
using cnested_cmp = NestedCmp<CEP>;
using req_cmp = ReqCmp<EP>;
using creq_cmp = ReqCmp<CEP>;
static_assert(size::value == (noexcept(W<long>()) ? sizeof(char) : sizeof(int)));
static_assert(al::value == (noexcept(W<long>()) ? alignof(char) : alignof(int)));
static_assert(csize::value == sizeof(int) && cal::value == alignof(int));
static_assert(__is_same(add, int) == noexcept(W<long>()) && __is_same(cadd, int));
static_assert(!__is_same(add, long long) == noexcept(W<long>()));
static_assert(bc::value == !noexcept(W<long>()) && cbc::value);
static_assert(value_cmp::value && cvalue_cmp::value && nested_cmp::value && cnested_cmp::value);
static_assert(req_cmp::value && creq_cmp::value);
// `NestedCmp` also completes an `IC`, which counts (WP-6366). This does not.
template <class U> using NamedCmp = decltype(static_cast<IC<bool, U{} == U{}> *>(nullptr));
using named_cmp = NamedCmp<EP>;
using cnamed_cmp = NamedCmp<CEP>;

#ifdef WP5292_LIBSTDCXX
#include <concepts>
#include <functional>
#include <optional>
#include <type_traits>
template <class U> struct HE { unsigned long operator()(U) const noexcept; };
template <class U> using S9 = IC<bool, std::is_invocable_v<HE<U>, U>>;
template <class U> using S4 = IC<bool, std::__and_v<std::is_copy_constructible<U>, std::is_copy_assignable<U>>>;
template <class U> using L8 = IC<bool, std::equality_comparable<U>>;
template <class U> using L9 = IC<bool, std::totally_ordered<U>>;
template <class U> using Hash = IC<bool, std::is_invocable_v<std::hash<U>, U>>;
template <class U> struct Opt : std::optional<U> {};
using s9 = S9<E9>;
using cs9 = S9<CE9>;
using s4 = S4<E9>;
using cs4 = S4<CE9>;
using l8 = L8<E9>;
using cl8 = L8<CE9>;
using l9 = L9<E9>;
using cl9 = L9<CE9>;
using hash = Hash<E9>;
using chash = Hash<CE9>;
static_assert(s9::value && cs9::value && s4::value && cs4::value);
static_assert(l8::value && cl8::value && l9::value && cl9::value);
static_assert(hash::value && chash::value);
static_assert(__is_base_of(std::optional<E9>, Opt<E9>));
static_assert(__is_base_of(std::optional<CE9>, Opt<CE9>));
#endif
