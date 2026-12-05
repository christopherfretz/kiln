// WP-4607: the check also applies when T is deduced before the bound.
//@ std: c++20
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 29:18 error "call to 'gnu_vector' is ambiguous"
//@ diag: 18:29 note "candidate function [with T = unsigned char, N = '\\x04']"
//@ diag: 19:24 note "candidate function [with T = unsigned char]"
//@ diag: 30:18 error "call to 'ext_vector' is ambiguous"
//@ diag: 23:29 note "candidate function [with T = unsigned char, N = '\\x04']"
//@ diag: 24:24 note "candidate function [with T = unsigned char]"
//@ diag: 31:18 error "call to 'bit_width' is ambiguous"
//@ diag: 26:29 note "candidate function [with T = unsigned char, N = '\\x04']"
//@ diag: 27:24 note "candidate function [with T = unsigned char]"

template<class T, T N> using Bytes = char __attribute__((vector_size(N)));
using Byte4 = Bytes<unsigned, 4>;
template<class T, T N> char gnu_vector(Bytes<T, N>, T);
template<class T> long gnu_vector(Byte4, T);

template<class T, T N> using Lanes = char __attribute__((ext_vector_type(N)));
using Lane4 = Lanes<unsigned, 4>;
template<class T, T N> char ext_vector(T, Lanes<T, N>);
template<class T> long ext_vector(T, Lane4);

template<class T, T N> char bit_width(T, _BitInt(N));
template<class T> long bit_width(T, _BitInt(4));

long r0 = sizeof(gnu_vector(Byte4{}, (unsigned char)0));
long r1 = sizeof(ext_vector((unsigned char)0, Lane4{}));
long r2 = sizeof(bit_width((unsigned char)0, (_BitInt(4))0));
