// A fixed address space orders ahead of a deduced one, and a symbolic
// address-space type can tie a bound to another parameter.
// [temp.deduct.partial], WP-4585.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
#define AS(n) __attribute__((address_space(n)))
using Byte = unsigned char;
template<int V> struct Choice { static constexpr int value = V; };

template<class T, T N> Choice<1> fixed(int AS(N)*);
template<class = void> Choice<2> fixed(int AS(4)*);
static_assert(decltype(fixed((int AS(4)*)0))::value == 2);

template<class T, T N> Choice<1> symbolic(int AS(N)*, T);
template<class T, class U, U M> Choice<2> symbolic(int AS(M)*, T);
static_assert(decltype(symbolic((int AS(4)*)0, (Byte)0))::value == 1);
