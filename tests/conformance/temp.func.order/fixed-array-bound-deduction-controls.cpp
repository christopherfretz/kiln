// WP-4584: a concrete T, a fixed NTTP type, a placeholder and a
// non-deduced NTTP type still allow the fixed-size overload to win.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
int a3[3], a300[300];

template<class T, T N> char concrete(int (&)[N], T);
template<class = void> long concrete(int (&)[3], unsigned char);
static_assert(__is_same(decltype(concrete(a3, (unsigned char)0)), long));

template<class T, unsigned char N> char fixed(int (&)[N], T);
template<class T> long fixed(int (&)[3], T);
static_assert(__is_same(decltype(fixed(a3, (unsigned char)0)), long));

template<class T, auto N> char placeholder(int (&)[N], T);
template<class T> long placeholder(int (&)[3], T);
static_assert(__is_same(decltype(placeholder(a3, (unsigned char)0)), long));

template<class T, decltype(T{}) N> char non_deduced(int (&)[N], T);
template<class T> long non_deduced(int (&)[3], T);
static_assert(__is_same(decltype(non_deduced(a3, (unsigned char)0)), long));

// The array bound alone supplies size_t and its value. The fixed bound
// is more specialized, and an ordinary bound deduction retains its type.
template<class T, T N> char from_bound(int (&)[N]);
template<class = void> long from_bound(int (&)[3]);
template<class T, T N> auto bound_type(int (&)[N]) -> decltype(N);
static_assert(__is_same(decltype(from_bound(a3)), long));
static_assert(__is_same(decltype(bound_type(a3)), decltype(sizeof(0))));
static_assert(__is_same(decltype(bound_type(a300)), decltype(sizeof(0))));

// When a call deduces unsigned char separately, the bound must fit it.
template<class T, T N> char fits(int (&)[N], T);
long fits(...);
static_assert(__is_same(decltype(fits(a3, (unsigned char)0)), char));
static_assert(__is_same(decltype(fits(a300, (unsigned char)0)), long));
