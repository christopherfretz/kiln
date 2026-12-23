// Address arithmetic on an array of unknown bound folds, but an index into it
// is not a constant expression; the difference of two equal addresses is one
// (WP-5584).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 27:16 error "constexpr variable 'difference' must be initialized by a constant expression"
//@ diag: 28:15 error "constexpr variable 'called' must be initialized by a constant expression"
//@ diag: 29:15 error "variable does not have a constant initializer"
//@ diag: 30:15 error "static assertion expression is not an integral constant expression"
//@ diag: 31:25 error "non-type template argument is not a constant expression"
//@ diag: 32:16 error "constexpr variable 'unrelated' must be initialized by a constant expression"
//@ diag: 32:30 note "to unrelated zero-sized objects"
extern const int a[];
extern const int b[];
constexpr int d(const int *p, const int *q) { return (int)(p - q); }
static_assert(__builtin_constant_p(&a[1] - a));
static_assert(__builtin_constant_p(d(&a[1], a)));
static_assert(!__builtin_constant_p(a[1]));
static_assert(!__builtin_constant_p(&a[1] < &a[2]));
static_assert(a - a == 0 && d(a, a) == 0 && d(&a[0], a) == 0);
static_assert(!__builtin_constant_p(&a[1] == &b[1]) && !__builtin_constant_p(a == b));
template <int N> struct Value { static constexpr int v = N; };
int argument = Value<__builtin_constant_p(&a[1] - a) ? 5 : 6>::v;
char bound[__builtin_constant_p(&a[1] - a) ? 5 : 6];
static_assert(sizeof bound == 5);

constexpr long difference = &a[1] - a;
constexpr int called = d(&a[1], a);
constinit int initialized = d(&a[1], a);
static_assert(&a[1] - a == 1);
int as_argument = Value<d(&a[1], a)>::v;
constexpr bool unrelated = a != b;
