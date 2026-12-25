// [class.copy.ctor]/10, [class.copy.assign]/7: the implicit copy and move
// members of an anonymous struct are deleted as its members require, and with
// them those of the enclosing class (WP-6566). clang 19 does not do it for an
// anonymous struct of a class template; nor does kiln at level 19
// (docs/status/deviations.md). `N` counts for the class, `N##T` for the
// template.
//@ std: c++20
//@ args: -Wno-defaulted-function-deleted
//@ skip(gcc): g++ allows no member with a constructor in an anonymous struct
struct NoCopy { NoCopy() = default; NoCopy(const NoCopy &) = delete; NoCopy &operator=(const NoCopy &) = delete; int i; };
struct MoveOnly { MoveOnly() = default; MoveOnly(MoveOnly &&) = default; MoveOnly &operator=(MoveOnly &&) = default; int i; };
struct Provided { Provided() = default; Provided(const Provided &); Provided &operator=(const Provided &); int i; };
struct NoDtor { ~NoDtor() = delete; int i; };
// A mutable member is copied as a non-const lvalue, also by the move members.
struct NonConst { NonConst() = default; NonConst(NonConst &); NonConst(const NonConst &) = delete; NonConst &operator=(NonConst &); NonConst &operator=(const NonConst &) = delete; int i; };

// Copy constructible, move constructible, copy assignable, move assignable.
template <class T> constexpr int copies =
    __is_constructible(T, const T &) * 1000 + __is_constructible(T, T) * 100 + __is_assignable(T &, const T &) * 10 + __is_assignable(T &, T);
#define CHECK(N, PLAIN, LEVEL19, ...)                                          \
  namespace N { struct S { __VA_ARGS__ }; static_assert(copies<S> == PLAIN); } \
  namespace N##T { template <class T> struct S { __VA_ARGS__ };                \
  static_assert(copies<S<int>> == (__clang_major__ < 22 ? LEVEL19 : PLAIN)); }

CHECK(a, 1111, 1111, struct { int m; };)
CHECK(b, 0, 1111, struct { NoCopy m; };)
CHECK(c, 101, 1111, struct { MoveOnly m; };)
CHECK(d, 1111, 1111, struct { Provided m; };)
CHECK(e, 11, 11, struct { NoDtor m; };)
CHECK(f, 0, 1111, struct { NoCopy m[2]; };)
CHECK(g, 0, 1111, struct { struct { NoCopy m; }; int k; };)
CHECK(h, 101, 1111, struct { struct { MoveOnly m; }; int k; };)
CHECK(i, 0, 1111, struct { NoCopy m{}; };)
CHECK(j, 0, 1111, struct { mutable NoCopy m; };)
CHECK(k, 1111, 1111, struct { mutable NonConst m; };)
// In a union, and a union in it. The members of an anonymous union count for
// the class itself, at level 19 too.
CHECK(l, 0, 1111, union { struct { NoCopy m; }; int j; };)
CHECK(m, 0, 0, union { struct { Provided m; }; int j; };)
CHECK(n, 0, 1111, struct { union { NoCopy m; int j; }; int k; };)
CHECK(o, 0, 1111, struct { union { Provided m; int j; }; int k; };)
CHECK(p, 0, 0, union { NoCopy m; int j; };)
CHECK(q, 0, 0, union { Provided m; int j; };)
// The enclosing class's own copy, defaulted and user-provided.
CHECK(r, 0, 1111, struct { NoCopy m; }; S(const S &) = default; S &operator=(const S &) = default;)
CHECK(s, 1111, 1111, struct { NoCopy m; }; S(const S &) {} S &operator=(const S &) { return *this; })

// A base and a member of such a class.
struct Derived : b::S {};
struct Holder { b::S s; };
static_assert(copies<Derived> == 0 && copies<Holder> == 0);
template <class T> struct Dependent { struct { T m; }; };
static_assert(copies<Dependent<int>> == 1111);
static_assert(copies<Dependent<NoCopy>> == (__clang_major__ < 22 ? 1111 : 0));

// Nothing is left to copy a `const` move-only member with, so the class is
// not trivially copyable ([class.prop]/1).
struct Movable { struct { MoveOnly m; }; };
struct ConstMovable { struct { const MoveOnly m; }; };
static_assert(__is_trivially_copyable(Movable) && !__is_trivially_copyable(ConstMovable));
