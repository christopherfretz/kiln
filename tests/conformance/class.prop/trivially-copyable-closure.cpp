// [class.prop]/1, [expr.prim.lambda.closure]/13: a closure type with a
// capture has a deleted copy assignment operator. Where a capture's class
// has a non-trivial one, no compiler calls the closure type trivially
// copyable, nor a class that holds it. The standard library's layouts
// depend on the answer (WP-5832).
//@ std: c++20
//@ expect: compile-ok
struct Assign { int i; Assign &operator=(const Assign &); };
struct Copy { int i; Copy(const Copy &); };
struct Plain { int i; };
extern Assign a;
extern Copy c;
extern Plain p;
inline auto with_assign = [a = a] {};
inline auto with_copy = [c = c] {};
inline auto with_plain = [p = p] {};
inline auto by_reference = [&r = a] {};
inline auto nested = [l = with_assign] {};
using L = decltype(with_assign);
struct Member { L l; };
struct Array { L l[2]; };
struct Base : L {};
struct Deeper { Base b[2]; };
struct PlainMember { decltype(with_plain) l; };
template <class T> constexpr bool copyable = __is_trivially_copyable(T);

static_assert(!__is_trivially_copyable(L));
static_assert(!__is_trivially_copyable(L[2]));
static_assert(!copyable<L>);
static_assert(!__is_trivially_copyable(decltype(with_copy)));
static_assert(!__is_trivially_copyable(decltype(nested)));
static_assert(!__is_trivially_copyable(Member));
static_assert(!__is_trivially_copyable(Array));
static_assert(!__is_trivially_copyable(Base));
static_assert(!__is_trivially_copyable(Deeper));
static_assert(__is_trivially_copyable(decltype(with_plain)));
static_assert(__is_trivially_copyable(PlainMember));
static_assert(__is_trivially_copyable(decltype(by_reference)));
static_assert(!__is_assignable(L &, const L &));
