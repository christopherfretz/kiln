// WP-6272. A class whose copy or move assignment operator is deleted because
// a member's is missing, not because it is non-trivial. By the wording such a
// class is trivially copyable: [class.prop]/1 asks for the ELIGIBLE copy and
// move members only, and a deleted one is not eligible ([special]/6). clang
// 22 and 19 say no, and kiln follows them, because the answer decides
// layouts: libstdc++'s std::function stores a trivially copyable callable
// in place, and object files of kiln and clang share such objects
// (docs/status/deviations.md). g++ 13, 14 and 16.1 follow the wording here.
//
// This file holds every form found where the wording and clang differ in this
// direction. The first two parts are decided in one place
// (`Sema::missing_member_counts_trivial`), the third by clang's class bits.
//@ skip(gcc): g++ does not count a deleted assignment operator here
//@ std: c++20
//@ strict-diags
#include <bit>
#include <functional>
#include <optional>
#include <string_view>

struct E {};
struct I { int i; };
struct M { I &operator=(const I &) const; };

// 1. A `const` member (or array) of class type: no assignment operator of its
// class takes a `const` object, so the implicit ones are deleted
// ([class.copy.assign]/7). By the wording trivially copyable.
struct C1 { const E e; };
struct C2 { const I i; int j; };
struct C3 { const E e[2]; };
struct C4 { const I i = {}; };
struct C7 { const M m; };
struct C8 : E { const E e; };
static_assert(!__is_trivially_copyable(C1) && !__is_trivial(C1));
static_assert(!__is_trivially_copyable(C2));
static_assert(!__is_trivially_copyable(C3) && !__is_trivial(C3));
static_assert(!__is_trivially_copyable(C4) && !__is_trivial(C4));
static_assert(!__is_trivially_copyable(C7) && !__is_trivial(C7));
static_assert(!__is_trivially_copyable(C8) && !__is_trivial(C8));
static_assert(!__is_trivially_copyable(const C1) && !__is_trivially_copyable(C1[2]));

// The member's class: every special member trivial but the one named.
template <class X> struct In { const X m; };
template <class X> struct InArray { const X m[2]; };
template <class X> constexpr bool tc = __is_trivially_copyable(In<X>) || __is_trivially_copyable(InArray<X>);
struct Dc { int i; Dc(); };
struct DcDel { int i; DcDel() = delete; };
class DcPriv { DcPriv(); public: int i; };
struct McDel { int i; McDel(const McDel &) = default; McDel(McDel &&) = delete; McDel &operator=(const McDel &) = default; McDel &operator=(McDel &&) = default; };
struct CaDel { int i; CaDel(const CaDel &) = default; CaDel(CaDel &&) = default; CaDel &operator=(const CaDel &) = delete; CaDel &operator=(CaDel &&) = default; };
struct MaDel { int i; MaDel(const MaDel &) = default; MaDel(MaDel &&) = default; MaDel &operator=(const MaDel &) = default; MaDel &operator=(MaDel &&) = delete; };
struct BothDel { int i; BothDel(const BothDel &) = default; BothDel(BothDel &&) = default; BothDel &operator=(const BothDel &) = delete; BothDel &operator=(BothDel &&) = delete; };
struct MovesDel { int i; MovesDel(const MovesDel &) = default; MovesDel(MovesDel &&) = delete; MovesDel &operator=(const MovesDel &) = default; MovesDel &operator=(MovesDel &&) = delete; };
struct OnlyCc { int i; OnlyCc() = default; OnlyCc(const OnlyCc &) = default; };
template <bool B> struct Con { int i; Con(const Con &) = default; Con &operator=(const Con &); Con &operator=(const Con &) requires B = default; };
template <bool B> struct Unsat { int i; Unsat(const Unsat &) = default; Unsat &operator=(const Unsat &) requires B; Unsat &operator=(const Unsat &) = default; };
static_assert(!tc<I> && !tc<Dc> && !tc<DcDel> && !tc<DcPriv> && !tc<McDel> && !tc<CaDel> && !tc<MaDel>);
static_assert(!tc<BothDel> && !tc<MovesDel> && !tc<OnlyCc> && !tc<Con<true>> && !tc<Unsat<false>>);

// Library classes.
static_assert(!__is_trivially_copyable(In<std::optional<int>>));
static_assert(!__is_trivially_copyable(In<std::reference_wrapper<int>>));
static_assert(!__is_trivially_copyable(In<std::string_view>));

// 2. One level deeper clang says yes: the class that holds a C1 copies it
// with C1's copy members, whose triviality is that of E's.
struct C9 { C2 c; };
static_assert(__is_trivially_copyable(C9));
static_assert(__is_trivially_copyable(In<C1>) == false);

// The wording allows this program: `Fn` is trivially copyable by
// [class.prop]/1, so `std::bit_cast` takes it. g++ accepts it; clang 22 and 19
// and kiln do not.
struct Fn { const I e; };
template <class T> concept Castable = requires(const T &t) { std::bit_cast<int>(t); };
static_assert(!Castable<Fn>);
static_assert(Castable<I>);

// 3. A deleted member of an unusual form, and a copy member whose constraints
// are not satisfied, count for clang.
struct ByValue { int i; ByValue(const ByValue &) = default; ByValue &operator=(ByValue) = delete; };
struct Variadic { int i; Variadic(const Variadic &, ...) = delete; Variadic(Variadic &&) = default; };
struct DefArg { int i; DefArg(const DefArg &, int = 0) = delete; DefArg(DefArg &&) = default; DefArg &operator=(DefArg &&) = default; };
template <bool B> struct Ca { int i; Ca(const Ca &) = default; Ca &operator=(const Ca &) requires B; };
template <bool B> struct CaDef { int i; CaDef(const CaDef &) = default; CaDef &operator=(const CaDef &) requires B = default; };
template <bool B> struct Cc { int i; Cc(const Cc &) requires B = default; };
static_assert(!__is_trivially_copyable(ByValue) && !__is_trivially_copyable(Variadic) && !__is_trivially_copyable(DefArg));
static_assert(!__is_trivially_copyable(Ca<false>) && !__is_trivially_copyable(CaDef<false>) && !__is_trivially_copyable(Cc<false>));

// 4. Controls: a scalar `const` member, a reference, a mutable class member.
struct T1 { const int x; };
struct T2 { mutable I i; };
struct T3 { E e; I i; };
struct T4 { I &r; };
static_assert(__is_trivially_copyable(T1) && __is_trivially_copyable(T2) && __is_trivially_copyable(T3) && __is_trivially_copyable(T4));

// The traits that select a member by overload resolution do not change.
static_assert(!__is_assignable(C1 &, const C1 &) && !__is_trivially_assignable(C1 &, C1 &&));
static_assert(__is_trivially_constructible(C1, const C1 &) && __is_trivially_constructible(C1, C1 &&));
static_assert(!__is_trivially_assignable(C2 &, const C2 &) && __is_trivially_constructible(C2, const C2 &));
