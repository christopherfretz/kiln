// [conv.ptr]/3, [expr.static.cast]/2: converting a null pointer to a
// non-zero-offset base class subobject preserves null and is a valid
// constant expression (`Op::Field` aux 1 must not taint or mark impure;
// WP-3772).
//@ expect: compile-ok
struct A { int a; };
struct B { int b; };
struct D : A, B {};
constexpr D *pd = nullptr;
const bool y = static_cast<B *>(pd) == nullptr;
static_assert(y);
constexpr bool f(D *p) { B *b = p; return b == nullptr; }
const bool w = f(nullptr);
static_assert(w);
