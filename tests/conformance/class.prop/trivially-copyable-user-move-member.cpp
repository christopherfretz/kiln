// [class.prop]/1, [special]/6: a class that holds a class with a user-provided
// move member, and whose own copy and move members are all deleted or whose
// destructor is. No member is eligible, or the destructor is deleted, so it is
// not trivially copyable. clang 22 and 19 alone say yes, and accept a
// `__builtin_bit_cast` that copies the bytes of a class whose move is a call.
// The wording decides (WP-6272, docs/status/deviations.md).
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang says that these classes are trivially copyable
//@ strict-diags
#include <bit>

struct MoveOnly { int i; MoveOnly() = default; MoveOnly(MoveOnly &&); MoveOnly &operator=(MoveOnly &&); };
struct MoveCtorOnly { int i; MoveCtorOnly() = default; MoveCtorOnly(MoveCtorOnly &&); };
struct MoveCtor { int i; MoveCtor() = default; MoveCtor(const MoveCtor &) = default; MoveCtor(MoveCtor &&); MoveCtor &operator=(const MoveCtor &) = default; MoveCtor &operator=(MoveCtor &&) = default; ~MoveCtor() = default; };
struct MoveAssign { int i; MoveAssign() = default; MoveAssign(const MoveAssign &) = default; MoveAssign(MoveAssign &&) = default; MoveAssign &operator=(const MoveAssign &) = default; MoveAssign &operator=(MoveAssign &&); ~MoveAssign() = default; };

template <class X> struct Const { const X m; };
template <class X> struct Deep { Const<X> y; };
template <class X> struct NoDtor { X m; ~NoDtor() = delete; };
template <class X> struct NoCopy { X m; NoCopy(const NoCopy &) = delete; NoCopy &operator=(const NoCopy &) = delete; };
template <class X> struct NoAssign { X m; NoAssign(const NoAssign &) = default; NoAssign &operator=(const NoAssign &) = delete; };
template <class X> struct NoCopyCtor { X m; NoCopyCtor(const NoCopyCtor &) = delete; NoCopyCtor &operator=(const NoCopyCtor &) = default; };
template <class X> struct CopyCtor { X m; CopyCtor(const CopyCtor &) = default; };

template <class T> struct Bytes { char c[sizeof(T)]; };
#ifdef __clang__
template <class T> concept castable = requires(const T &t) { __builtin_bit_cast(Bytes<T>, t); };
#else // a hard error in g++
template <class T> concept castable = requires(const T &t) { std::bit_cast<Bytes<T>>(t); };
#endif
template <class... T> constexpr bool none = (!__is_trivially_copyable(T) && ...) && (!castable<T> && ...);
static_assert(none<Deep<MoveOnly>, Deep<MoveCtorOnly>>);
static_assert(none<NoDtor<MoveCtor>, NoDtor<MoveAssign>, NoDtor<MoveOnly>>);
static_assert(none<NoCopy<MoveCtor>, NoCopy<MoveAssign>, NoCopy<MoveOnly>>);
static_assert(none<NoAssign<MoveOnly>, NoCopyCtor<MoveOnly>, CopyCtor<MoveOnly>>);

// The member can be deeper.
static_assert(none<NoDtor<Deep<MoveCtor>>, NoCopy<Deep<MoveCtor>>, NoCopy<NoAssign<MoveAssign>>>);

// With an eligible trivial member the wording says yes, as clang. g++ says no.
#ifdef __clang__
template <class... T> constexpr bool all = (__is_trivially_copyable(T) && ...) && (castable<T> && ...);
static_assert(all<Deep<MoveCtor>, NoAssign<MoveCtor>, NoCopyCtor<MoveCtor>, CopyCtor<MoveCtor>>);
static_assert(all<Deep<MoveAssign>, NoAssign<MoveAssign>, NoCopyCtor<MoveAssign>, CopyCtor<MoveAssign>>);
#endif

// Not in this group: clang and g++ both say no (`const` member: no function to
// call for the move assignment), or both say yes (no user-provided member).
static_assert(none<Const<MoveCtor>, Const<MoveAssign>, Const<Deep<MoveCtor>>>);
struct Deleted { int i; Deleted(const Deleted &) = delete; Deleted(Deleted &&) = default; Deleted &operator=(const Deleted &) = default; };
static_assert(__is_trivially_copyable(Deep<Deleted>) && __is_trivially_copyable(NoCopy<Deleted>) && __is_trivially_copyable(NoDtor<Deleted>));
