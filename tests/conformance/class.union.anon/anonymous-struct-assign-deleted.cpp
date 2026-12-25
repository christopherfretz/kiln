// [class.copy.assign]/7: a `const` or a reference member of an anonymous
// struct deletes the copy and move assignment operators of the enclosing
// class (WP-6566). clang 19 keeps them for the traits unless the anonymous
// struct is no template's and overload resolution is needed for a member;
// so does kiln at level 19 (docs/status/deviations.md).
//@ std: c++20
#if defined __clang_major__ && __clang_major__ < 22
constexpr bool level19 = true;
#else
constexpr bool level19 = false;
#endif
template <class T> constexpr int copies =
    __is_constructible(T, const T &) * 1000 + __is_constructible(T, T) * 100 + __is_assignable(T &, const T &) * 10 + __is_assignable(T &, T);
constexpr int deleted = 1100, late = level19 ? 1111 : deleted;
struct Plain { int i; };

struct Const { struct { const int c; }; };
static_assert(copies<Const> == late);
struct ConstInit { struct { const int c = 1; }; };
static_assert(copies<ConstInit> == late);
struct ConstArray { struct { const int c[2]; }; };
static_assert(copies<ConstArray> == late);
struct ConstClass { struct { const Plain p; }; };
static_assert(copies<ConstClass> == deleted); // overload resolution, at level 19 too
struct Reference { struct { int &r; }; };
static_assert(copies<Reference> == late);
struct Deep { struct { struct { const int c; }; int k; }; };
static_assert(copies<Deep> == late);
struct InUnion { union { struct { const int c; }; int j; }; };
static_assert(copies<InUnion> == late);
struct Mutable { struct { mutable int m; }; };
static_assert(copies<Mutable> == 1111);
struct Derived : Const {};
struct Holder { Const c; };
static_assert(copies<Derived> == late && copies<Holder> == late);
template <class T> struct Template { struct { T m; }; };
static_assert(copies<Template<const int>> == late);
static_assert(copies<Template<const Plain>> == late);
static_assert(copies<Template<int &>> == late);
static_assert(copies<Template<int>> == 1111);
