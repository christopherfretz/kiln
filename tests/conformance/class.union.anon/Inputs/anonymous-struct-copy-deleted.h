// [class.copy.ctor]/10, [class.copy.assign]/7: the implicit copy and move
// members of an anonymous struct are deleted as its members require, and with
// them those of the enclosing class (WP-6272).
struct NoCopy { NoCopy() = default; NoCopy(const NoCopy &) = delete; NoCopy &operator=(const NoCopy &) = delete; int i; };
struct MoveOnly { MoveOnly() = default; MoveOnly(MoveOnly &&) = default; MoveOnly &operator=(MoveOnly &&) = default; int i; };
struct Provided { Provided() = default; Provided(const Provided &); Provided &operator=(const Provided &); int i; };
struct NoDtor { ~NoDtor() = delete; int i; };

// Copy constructible, move constructible, copy assignable, move assignable.
template <class T> constexpr int copies =
    __is_constructible(T, const T &) * 1000 + __is_constructible(T, T) * 100 + __is_assignable(T &, const T &) * 10 + __is_assignable(T &, T);

template <class T> struct Struct { struct { T m; }; };
static_assert(copies<Struct<int>> == 1111);
static_assert(copies<Struct<NoCopy>> == 0);
static_assert(copies<Struct<MoveOnly>> == 101);
static_assert(copies<Struct<Provided>> == 1111);
static_assert(copies<Struct<NoDtor>> == 11);

template <class T> struct Array { struct { T m[2]; }; };
static_assert(copies<Array<NoCopy>> == 0);
template <class T> struct Deep { struct { struct { T m; }; int k; }; };
static_assert(copies<Deep<int>> == 1111);
static_assert(copies<Deep<NoCopy>> == 0);
static_assert(copies<Deep<MoveOnly>> == 101);
template <class T> struct Init { struct { T m{}; }; };
static_assert(copies<Init<int>> == 1111);
static_assert(copies<Init<NoCopy>> == 0);
// A mutable member is copied as a non-const lvalue, also by the move members.
struct NonConst { NonConst() = default; NonConst(NonConst &); NonConst(const NonConst &) = delete; NonConst &operator=(NonConst &); NonConst &operator=(const NonConst &) = delete; int i; };
template <class T> struct Mutable { struct { mutable T m; }; };
static_assert(copies<Mutable<int>> == 1111);
static_assert(copies<Mutable<NoCopy>> == 0);
static_assert(copies<Mutable<NonConst>> == 1111);

// In a union, and a union in it.
template <class T> struct InUnion { union { struct { T m; }; int j; }; };
static_assert(copies<InUnion<int>> == 1111);
static_assert(copies<InUnion<NoCopy>> == 0);
static_assert(copies<InUnion<Provided>> == 0);
template <class T> struct AroundUnion { struct { union { T m; int j; }; int k; }; };
static_assert(copies<AroundUnion<int>> == 1111);
static_assert(copies<AroundUnion<NoCopy>> == 0);
static_assert(copies<AroundUnion<Provided>> == 0);
template <class T> union Union { struct { T m; }; int j; };
static_assert(copies<Union<int>> == 1111);
static_assert(copies<Union<NoCopy>> == 0);
template <class T> struct AnonymousUnion { union { T m; int j; }; };
static_assert(copies<AnonymousUnion<int>> == 1111);
static_assert(copies<AnonymousUnion<NoCopy>> == 0);
static_assert(copies<AnonymousUnion<Provided>> == 0);

// Nothing is left to copy a `const` move-only member with, so the class is
// not trivially copyable ([class.prop]/1).
struct Movable { struct { MoveOnly m; }; };
struct ConstMovable { struct { const MoveOnly m; }; };
static_assert(__is_trivially_copyable(Movable) && !__is_trivially_copyable(ConstMovable));

// The enclosing class: a base, a member, its own defaulted and user-provided copy.
struct Derived : Struct<NoCopy> {};
struct Holder { Struct<NoCopy> s; };
static_assert(copies<Derived> == 0 && copies<Holder> == 0);
template <class T> struct Defaulted { struct { T m; }; Defaulted(const Defaulted &) = default; Defaulted &operator=(const Defaulted &) = default; };
static_assert(copies<Defaulted<int>> == 1111);
static_assert(copies<Defaulted<NoCopy>> == 0);
template <class T> struct UserCopy { struct { T m; }; UserCopy(const UserCopy &) {} UserCopy &operator=(const UserCopy &) { return *this; } };
static_assert(copies<UserCopy<NoCopy>> == 1111);
