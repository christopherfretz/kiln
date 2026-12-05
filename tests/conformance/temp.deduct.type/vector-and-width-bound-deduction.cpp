// WP-4632. [temp.deduct.type]/14. Different bounds cannot supply
// conflicting types for one otherwise undeduced type parameter.
//@ std: c++20

using GNU = char __attribute__((vector_size(4)));
using Ext = char __attribute__((ext_vector_type(4)));
template<class T, T N> using G = char __attribute__((vector_size(N)));
template<class T, T N> using E = char __attribute__((ext_vector_type(N)));

template<class T, T N> char g(G<T,N>, _BitInt(N));
long g(...);
template<class T, T N> char e(E<T,N>, _BitInt(N));
long e(...);
template<class T, T N> char a(int (&)[N], _BitInt(N));
long a(...);

int buffer[4];
static_assert(__is_same(decltype(g(GNU{}, (_BitInt(4))0)), long));
static_assert(__is_same(decltype(e(Ext{}, (_BitInt(4))0)), char));
static_assert(__is_same(decltype(a(buffer, (_BitInt(4))0)), long));
