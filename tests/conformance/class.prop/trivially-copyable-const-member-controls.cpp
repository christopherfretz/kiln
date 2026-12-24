// [class.prop]/1: holders of a class that is trivially copyable by the wording
// though clang says no (trivially-copyable-const-member.h). The holder must not
// be trivially copyable: it has a user-provided copy or move member or
// destructor, a virtual function or base, a member that is not trivially
// copyable, or no eligible copy or move member. A wrong yes would let
// `std::bit_cast` copy the bytes of a class whose copy is a call (WP-6272).
//@ std: c++20
//@ strict-diags
#include <array>
#include <bit>
#include <utility>

struct I { int i; };
struct Assign { int i; Assign(const Assign &) = default; Assign &operator=(const Assign &); };
template <class X> struct In { const X m; };
template <class X> struct InArray { const X m[2]; };
struct ByValue { int i; ByValue(const ByValue &) = default; ByValue &operator=(ByValue) = delete; };
template <bool B> struct Ca { int i; Ca(const Ca &) = default; Ca &operator=(const Ca &) requires B; };

template <class T> struct UserCopy { T m; UserCopy(const UserCopy &); };
template <class T> struct UserMove { T m; UserMove(const UserMove &) = default; UserMove(UserMove &&); };
template <class T> struct UserMoveOnly { T m; UserMoveOnly(UserMoveOnly &&); };
template <class T> struct UserAssign { T m; UserAssign(const UserAssign &) = default; UserAssign &operator=(const UserAssign &); };
template <class T> struct UserMoveAssign { T m; UserMoveAssign(const UserMoveAssign &) = default; UserMoveAssign &operator=(UserMoveAssign &&); };
template <class T> struct UserCopyAssignDeleted { T m; UserCopyAssignDeleted(const UserCopyAssignDeleted &); UserCopyAssignDeleted &operator=(const UserCopyAssignDeleted &) = delete; };
template <class T> class PrivateCopy { PrivateCopy(const PrivateCopy &); public: T m; };
template <class T> class PrivateAssign { PrivateAssign &operator=(const PrivateAssign &); public: T m; PrivateAssign(const PrivateAssign &) = default; };
template <class T> struct AwayUserAssign { T m; AwayUserAssign(const AwayUserAssign &) requires false = default; AwayUserAssign &operator=(const AwayUserAssign &); };
template <class T> struct UserDtor { T m; ~UserDtor(); };
template <class T> struct VirtualBase : virtual T {};
template <class T> struct VirtualFunction { T m; virtual void f(); };
template <class T> struct BesideUserAssign { const T m; Assign a; };
template <class T> struct BesideUserAssignDeleted { const T m; Assign a; BesideUserAssignDeleted(const BesideUserAssignDeleted &) = default; BesideUserAssignDeleted &operator=(const BesideUserAssignDeleted &) = delete; };
template <class T> struct BesidePair { T m; const std::pair<int, int> p; };
template <class T> struct Deeper { const UserCopy<T> m; };

template <class T> concept castable = requires(const T &t) { std::bit_cast<std::array<char, sizeof(T)>>(t); };
template <class... T> constexpr bool none = (!__is_trivially_copyable(T) && ...) && (!castable<T> && ...);
template <class T> constexpr bool holders =
    none<UserCopy<T>, UserMove<T>, UserMoveOnly<T>, UserAssign<T>, UserMoveAssign<T>, UserCopyAssignDeleted<T>,
         PrivateCopy<T>, PrivateAssign<T>, AwayUserAssign<T>, UserDtor<T>, VirtualBase<T>, VirtualFunction<T>,
         BesideUserAssign<T>, BesideUserAssignDeleted<T>, BesidePair<T>, Deeper<T>>;
static_assert(holders<In<I>> && holders<InArray<I>> && holders<In<In<I>>> && holders<ByValue> && holders<Ca<false>>);
static_assert(none<In<Assign>, In<UserAssign<I>>, In<std::pair<int, int>>>);

// No eligible copy or move member. g++ 13, 14 and 16.1 say yes.
#ifdef __clang__
template <class T> struct Volatile { volatile T m; };
template <class T> struct ConstVolatile { const volatile T m; };
template <class T> struct BesideVolatile { const T m; volatile I v; };
template <class T> struct Away { T m; Away(const Away &) requires false = default; Away &operator=(const Away &) = delete; };
template <class T> struct AllAway { T m; AllAway(const AllAway &) requires false = default; AllAway(AllAway &&) requires false = default; AllAway &operator=(const AllAway &) requires false = default; AllAway &operator=(AllAway &&) requires false = default; };
template <class T> constexpr bool not_eligible = none<Volatile<T>, ConstVolatile<T>, BesideVolatile<T>, Away<T>, AllAway<T>>;
static_assert(not_eligible<In<I>> && not_eligible<InArray<I>> && not_eligible<ByValue> && not_eligible<Ca<false>>);
#endif

// But a holder of `struct { const X m; }` with a deleted copy constructor in X
// is trivially copyable for clang and g++, so for kiln too, although its own
// copy and move members are all deleted: no member at any depth is
// user-provided. For the held class itself clang and the wording say no.
struct NoCopy { int i; NoCopy(const NoCopy &) = delete; };
struct MoveOnly { int i; MoveOnly(const MoveOnly &) = delete; MoveOnly(MoveOnly &&) = default; };
template <class T> struct Holder { In<T> m; };
template <class T> struct HolderNoCopy { In<T> m; HolderNoCopy(const HolderNoCopy &) = delete; HolderNoCopy &operator=(const HolderNoCopy &) = delete; };
template <class T> struct HolderNoDtor { In<T> m; ~HolderNoDtor() = delete; };
template <class T> constexpr bool held = __is_trivially_copyable(Holder<T>) && __is_trivially_copyable(HolderNoCopy<T>) && __is_trivially_copyable(HolderNoDtor<T>);
static_assert(held<NoCopy> && held<MoveOnly>);
#ifdef __clang__
static_assert(!__is_trivially_copyable(In<NoCopy>) && !__is_trivially_copyable(In<MoveOnly>));
#endif
