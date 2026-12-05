// WP-4607: Clang 19 orders each fixed-bound overload first.
//@ std: c++20
//@ requires: clang<22
//@ expect: compile-ok
//@ strict-diags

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

static_assert(__is_same(decltype(gnu_vector(Byte4{}, (unsigned char)0)), long));
static_assert(__is_same(decltype(ext_vector((unsigned char)0, Lane4{})), long));
static_assert(__is_same(decltype(bit_width((unsigned char)0, (_BitInt(4))0)), long));
