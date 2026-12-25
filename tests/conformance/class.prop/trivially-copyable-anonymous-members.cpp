// [class.prop]/1, [special]/6: the members of anonymous unions and structs,
// and a user-provided member that only a deleted one displaces (WP-6272).
// clang 22, clang 19 and g++ agree on every line.
//@ std: c++20
//@ args: -Wno-defaulted-function-deleted
//@ skip(gcc): g++ allows no member with a constructor in an anonymous struct
template <class T> concept Any = sizeof(T) > 0;
template <class T> concept More = Any<T> && alignof(T) > 0;

// The union's own copy members are deleted for a variant member whose copy is
// not trivial. It is not trivially copyable where the copy would be made by a
// user-provided member, also if another member is trivial.
struct Moves { Moves() = default; Moves(const Moves &) = default; Moves(Moves &&); Moves &operator=(const Moves &) = default; Moves &operator=(Moves &&); int i; };
template <class T> union Union { T m; int j; };
template <class T> struct AnonymousUnion { union { T m; int j; }; };
template <class T> struct UnionInStruct { struct { union { T m; int j; }; int k; }; };
template <class T> struct StructInUnion { union { struct { T m; }; int j; }; };
template <class T> union UnionInUnion { union { T m; int j; }; int k; };
template <class T> struct AnonymousStruct { struct { T m; }; };
template <class T> struct NamedStruct { struct { T m; } n; };
template <class T> constexpr int holders =
    __is_trivially_copyable(Union<T>) + 2 * __is_trivially_copyable(AnonymousUnion<T>) + 4 * __is_trivially_copyable(UnionInStruct<T>) +
    8 * __is_trivially_copyable(StructInUnion<T>) + 16 * __is_trivially_copyable(UnionInUnion<T>) + 32 * __is_trivially_copyable(AnonymousStruct<T>) +
    64 * __is_trivially_copyable(NamedStruct<T>);
static_assert(holders<int> == 127);
static_assert(holders<const int> == 127);
static_assert(holders<Moves> == 0);

// A move assignment that nobody may call: the anonymous struct's own is
// deleted for it, but its members count as members of the enclosing class.
class PrivateMove { public: PrivateMove &operator=(const PrivateMove &) = default; PrivateMove(const PrivateMove &) = default; int i; private: PrivateMove &operator=(PrivateMove &&); };
struct Outer { struct { PrivateMove m; }; };
struct Nested { struct { struct { PrivateMove m; }; int k; }; };
struct Derived : Outer {};
static_assert(!__is_trivially_copyable(Outer) && !__is_trivially_copyable(Nested) && !__is_trivially_copyable(Derived));

// A copy member that its constraints take away leaves no copy member to call,
// and a union without a user-provided one keeps its value in its bytes.
static_assert(__has_unique_object_representations(Union<int>));
static_assert(__has_unique_object_representations(AnonymousUnion<int>));

// A `const` member is copied by its copy constructor only. One whose
// user-provided member a deleted member with stronger constraints displaces
// leaves nothing to copy the holder with.
template <class T> struct DeletedCopy { int i; DeletedCopy(const DeletedCopy &) requires Any<T>; DeletedCopy(const DeletedCopy &) requires More<T> = delete; };
template <class T> struct DeletedMove { int i; DeletedMove(DeletedMove &&) requires Any<T>; DeletedMove(DeletedMove &&) requires More<T> = delete; DeletedMove(const DeletedMove &) = default; };
template <class T> struct DeletedAssign { int i; DeletedAssign &operator=(const DeletedAssign &) requires Any<T>; DeletedAssign &operator=(const DeletedAssign &) requires More<T> = delete; };
template <class T> struct DefaultedCopy { int i; DefaultedCopy(const DefaultedCopy &) requires Any<T>; DefaultedCopy(const DefaultedCopy &) requires More<T> = default; };
template <class T> struct Holder { T m; };
template <class T> struct ConstHolder { const T m; };
static_assert(!__is_trivially_copyable(ConstHolder<DeletedCopy<int>>));
static_assert(!__is_trivially_copyable(ConstHolder<DeletedMove<int>>));
static_assert(!__is_trivially_copyable(ConstHolder<DeletedAssign<int>>));
static_assert(__is_trivially_copyable(DefaultedCopy<int>) && __is_trivially_copyable(Holder<DefaultedCopy<int>>));
