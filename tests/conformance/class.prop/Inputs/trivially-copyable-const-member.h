// Classes that are trivially copyable by the wording and for g++ 13, 14 and
// 16.1, and not for clang 22 and 19 (WP-6272). [class.prop]/1 asks for the
// ELIGIBLE copy and move members only, and by [special]/6 a deleted one, or one
// whose constraints are not satisfied, is not eligible. clang counts it as
// non-trivial. kiln follows the wording here, in every reader of the answer, so
// that valid programs are accepted (docs/status/deviations.md). One function
// decides it: `Sema::wording_decides_copyable`.
#include <atomic>
#include <functional>
#include <type_traits>
#include <utility>
#if __cplusplus >= 201703L
#include <optional>
#include <string_view>
#endif
#if __cplusplus >= 202002L
#include <bit>
#endif

template <class T> constexpr bool tc() {
  static_assert(std::is_trivially_copyable<T>::value == __is_trivially_copyable(T), "library");
  static_assert(__is_trivially_copyable(const T) == __is_trivially_copyable(T), "const");
  static_assert(__is_trivially_copyable(T[2]) == __is_trivially_copyable(T), "array");
  return __is_trivially_copyable(T);
}

// 1. A `const` member (or array) of class type: no assignment operator of its
// class takes a `const` object, so the implicit ones are deleted
// ([class.copy.assign]/7).
struct E {};
struct I { int i; };
struct Dc { int i; Dc(); };
struct DcDel { int i; DcDel() = delete; };
class DcPriv { DcPriv(); public: int i; };
struct McDel { int i; McDel(const McDel &) = default; McDel(McDel &&) = delete; McDel &operator=(const McDel &) = default; McDel &operator=(McDel &&) = default; };
struct CaDel { int i; CaDel(const CaDel &) = default; CaDel(CaDel &&) = default; CaDel &operator=(const CaDel &) = delete; CaDel &operator=(CaDel &&) = default; };
struct MaDel { int i; MaDel(const MaDel &) = default; MaDel(MaDel &&) = default; MaDel &operator=(const MaDel &) = default; MaDel &operator=(MaDel &&) = delete; };
struct BothDel { int i; BothDel(const BothDel &) = default; BothDel(BothDel &&) = default; BothDel &operator=(const BothDel &) = delete; BothDel &operator=(BothDel &&) = delete; };
struct MovesDel { int i; MovesDel(const MovesDel &) = default; MovesDel(MovesDel &&) = delete; MovesDel &operator=(const MovesDel &) = default; MovesDel &operator=(MovesDel &&) = delete; };
struct OnlyCc { int i; OnlyCc() = default; OnlyCc(const OnlyCc &) = default; };
template <class X> struct In { const X m; };
template <class X> struct InArray { const X m[2]; };
template <class X> struct Holds { X m; };
template <class X> struct Derived : X { int j; };
template <class X> constexpr bool around() {
  return tc<In<X>>() && tc<InArray<X>>() && tc<In<In<X>>>() && tc<Holds<In<X>>>() && tc<Derived<In<X>>>();
}
static_assert(around<E>() && around<I>() && around<Dc>() && around<DcDel>() && around<DcPriv>(), "");
static_assert(around<McDel>() && around<CaDel>() && around<MaDel>() && around<BothDel>(), "");
static_assert(around<MovesDel>() && around<OnlyCc>(), "");

// 2. A deleted member of an unusual form is no trivial one for clang.
struct ByValue { int i; ByValue(const ByValue &) = default; ByValue &operator=(ByValue) = delete; };
struct Variadic { int i; Variadic(const Variadic &, ...) = delete; Variadic(Variadic &&) = default; };
struct DefArg { int i; DefArg(const DefArg &, int = 0) = delete; DefArg(DefArg &&) = default; DefArg &operator=(DefArg &&) = default; };
static_assert(tc<ByValue>() && tc<Variadic>() && tc<DefArg>(), "");
static_assert(tc<Holds<ByValue>>() && tc<Derived<ByValue>>() && tc<In<ByValue>>(), "");
static_assert(tc<Holds<Variadic>>() && tc<Derived<Variadic>>() && tc<Holds<DefArg>>(), "");
#if __cplusplus >= 202002L
template <bool B> struct Ca { int i; Ca(const Ca &) = default; Ca &operator=(const Ca &) requires B; };
template <bool B> struct CaDef { int i; CaDef(const CaDef &) = default; CaDef &operator=(const CaDef &) requires B = default; };
template <bool B> struct Cc { int i; Cc(const Cc &) requires B = default; };
template <bool B> struct Con { int i; Con(const Con &) = default; Con &operator=(const Con &); Con &operator=(const Con &) requires B = default; };
template <bool B> struct Unsat { int i; Unsat(const Unsat &) = default; Unsat &operator=(const Unsat &) requires B; Unsat &operator=(const Unsat &) = default; };
static_assert(tc<Ca<false>>() && tc<CaDef<false>>() && tc<Cc<false>>() && tc<In<Con<true>>>() && tc<In<Unsat<false>>>());
static_assert(tc<Holds<Ca<false>>>() && tc<In<CaDef<false>>>() && tc<Holds<Cc<false>>>());
static_assert(!tc<Ca<true>>() && !tc<Con<false>>() && !tc<In<Con<false>>>() && !tc<In<Unsat<true>>>());
#endif

// 3. Library classes.
struct Ref { const std::reference_wrapper<int> r; };
static_assert(tc<Ref>(), "");
#if __cplusplus >= 201703L
struct View { const std::string_view name; };
struct Opt { const std::optional<int> o; };
static_assert(tc<View>() && tc<Opt>());
#endif

// 4. The other readers. A copy or move with the traits below selects a member
// by overload resolution and does not depend on the answer.
using C = In<I>;
void readers(C *a, C *b, C *c) {
  __atomic_load(a, b, 0);
  __atomic_store(a, b, 0);
  __atomic_exchange(a, b, c, 0);
  (void)__atomic_compare_exchange(a, b, c, false, 0, 0);
}
static_assert(__builtin_bit_cast(int, C{{7}}) == 7, "");
static_assert(__has_unique_object_representations(C), "");
static_assert(__is_trivially_constructible(C, const C &) && !__is_assignable(C &, const C &), "");
#if __cplusplus < 202002L
std::atomic<C> atom{C{{7}}}; // from C++20 on, [atomics.types.generic]/1 also wants the assignments
#endif
#if __cplusplus >= 202002L
static_assert(std::bit_cast<int>(C{{7}}) == 7);
#endif
#if __has_builtin(__builtin_clear_padding)
void pad(C *p, Ref *r) { __builtin_clear_padding(p); __builtin_clear_padding(r); }
#if __cplusplus >= 201703L
void pad(View *p, Opt *o) { __builtin_clear_padding(p); __builtin_clear_padding(o); }
#endif
#endif

// 5. Not these. Every compiler asked says no: the member has a user-provided
// assignment operator. Holders that must not be trivially copyable are in
// trivially-copyable-const-member-controls.cpp.
struct Assign { int i; Assign(const Assign &) = default; Assign &operator=(const Assign &); };
struct Deleted { Assign a; Deleted(const Deleted &) = default; Deleted &operator=(const Deleted &) = delete; };
static_assert(!tc<In<Assign>>() && !tc<Deleted>() && !tc<In<std::pair<int, int>>>() && !tc<In<Deleted>>(), "");
