// [class.copy.assign]/7: a `const` or a reference member of an anonymous
// struct deletes the copy and move assignment operators of the enclosing
// class (WP-6272).
template <class T> constexpr int copies =
    __is_constructible(T, const T &) * 1000 + __is_constructible(T, T) * 100 + __is_assignable(T &, const T &) * 10 + __is_assignable(T &, T);
struct Plain { int i; };

struct Const { struct { const int c; }; };
static_assert(copies<Const> == 1100);
struct ConstInit { struct { const int c = 1; }; };
static_assert(copies<ConstInit> == 1100);
struct ConstArray { struct { const int c[2]; }; };
static_assert(copies<ConstArray> == 1100);
struct ConstClass { struct { const Plain p; }; };
static_assert(copies<ConstClass> == 1100);
struct Reference { struct { int &r; }; };
static_assert(copies<Reference> == 1100);
struct Deep { struct { struct { const int c; }; int k; }; };
static_assert(copies<Deep> == 1100);
struct InUnion { union { struct { const int c; }; int j; }; };
static_assert(copies<InUnion> == 1100);
struct Mutable { struct { mutable int m; }; };
static_assert(copies<Mutable> == 1111);
struct Derived : Const {};
struct Holder { Const c; };
static_assert(copies<Derived> == 1100 && copies<Holder> == 1100);
template <class T> struct Template { struct { T m; }; };
static_assert(copies<Template<const int>> == 1100);
static_assert(copies<Template<int &>> == 1100);
static_assert(copies<Template<int>> == 1111);
