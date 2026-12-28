// Address arithmetic on an array of unknown bound folds; what needs its bound
// or an element does not. The difference of two equal addresses is a constant
// expression (WP-5584).
//@ std: c++20
//@ expect: compile-ok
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
