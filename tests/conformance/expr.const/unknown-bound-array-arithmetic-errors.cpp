// An index into an array of unknown bound is not a constant expression, though
// it folds, and neither is a comparison with another object (WP-5584).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 16:16 error "constexpr variable 'difference' must be initialized by a constant expression"
//@ diag: 17:15 error "constexpr variable 'called' must be initialized by a constant expression"
//@ diag: 18:15 error "variable does not have a constant initializer"
//@ diag: 19:15 error "static assertion expression is not an integral constant expression"
//@ diag: 20:25 error "non-type template argument is not a constant expression"
//@ diag: 21:16 error "constexpr variable 'unrelated' must be initialized by a constant expression"
//@ diag: 21:30 note "to unrelated zero-sized objects"
extern const int a[];
extern const int b[];
constexpr int d(const int *p, const int *q) { return (int)(p - q); }
template <int N> struct Value { static constexpr int v = N; };
constexpr long difference = &a[1] - a;
constexpr int called = d(&a[1], a);
constinit int initialized = d(&a[1], a);
static_assert(&a[1] - a == 1);
int as_argument = Value<d(&a[1], a)>::v;
constexpr bool unrelated = a != b;
