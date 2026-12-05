// WP-4562: substitute the type of each element of an expanded type pack.
// GCC 16.1 rejects even the fitting pair with mismatched pack lengths.
//@ expect: compile-ok
//@ std: c++20
//@ skip(gcc): GCC 16.1 rejects the fitting pair

template<class... Ts> struct Types {};
template<class... Ts, Ts... N> char heterogeneous(Types<Ts...>, int (&...values)[N]);
long heterogeneous(...);

int a128[128];
int a300[300];
static_assert(__is_same(decltype(heterogeneous(Types<unsigned char, short>{}, a128, a300)), char));
static_assert(__is_same(decltype(heterogeneous(Types<signed char, short>{}, a128, a300)), long));
static_assert(__is_same(decltype(heterogeneous(Types<unsigned char, unsigned char>{}, a128, a300)), long));
