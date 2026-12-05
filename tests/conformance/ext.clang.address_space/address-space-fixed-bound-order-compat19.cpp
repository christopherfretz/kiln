// Address-space comparison with a deduced constant parameter.
// [temp.deduct.partial], WP-4607.
//@ std: c++20
//@ requires: clang<22
//@ expect: compile-ok
//@ strict-diags
#define AS(n) __attribute__((address_space(n)))
using Byte = unsigned char;
template<class T, T N> char before(T, int AS(N)*);
template<class T> long before(T, int AS(4)*);
template<class T, T N> char after(int AS(N)*, T);
template<class T> long after(int AS(4)*, T);

static_assert(__is_same(decltype(before((Byte)0, (int AS(4)*)0)), long));
static_assert(__is_same(decltype(after((int AS(4)*)0, (Byte)0)), long));
