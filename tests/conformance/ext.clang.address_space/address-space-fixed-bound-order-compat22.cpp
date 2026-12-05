// Address-space comparison with a deduced constant parameter.
// [temp.deduct.partial], WP-4607.
//@ std: c++20
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 20:17 error "call to 'before' is ambiguous"
//@ diag: 15:29 note "candidate function [with T = unsigned char, N = '\\x04']"
//@ diag: 16:24 note "candidate function [with T = unsigned char]"
//@ diag: 21:17 error "call to 'after' is ambiguous"
//@ diag: 17:29 note "candidate function [with T = unsigned char, N = '\\x04']"
//@ diag: 18:24 note "candidate function [with T = unsigned char]"
#define AS(n) __attribute__((address_space(n)))
using Byte = unsigned char;
template<class T, T N> char before(T, int AS(N)*);
template<class T> long before(T, int AS(4)*);
template<class T, T N> char after(int AS(N)*, T);
template<class T> long after(int AS(4)*, T);

long a = sizeof(before((Byte)0, (int AS(4)*)0));
long b = sizeof(after((int AS(4)*)0, (Byte)0));
