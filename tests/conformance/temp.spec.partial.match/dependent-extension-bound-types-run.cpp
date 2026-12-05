// WP-4639. [temp.deduct.type]/14 and [temp.arg.nontype]/1:
// a partial specialization uses the independently deduced type
// for its bound argument, including in specializations it names.
//@ std: c++20
//@ expect: run
//@ stdout: 12121212

typedef unsigned char uc;
typedef char c4 __attribute__((vector_size(4)));
typedef int __attribute__((address_space(3))) as3;
template<class T, T N> using Bytes = char __attribute__((vector_size(N)));
template<class T, T N> using Space = int __attribute__((address_space(N)));
template<auto V> struct Tag { static int c() { static int n = 0; return ++n; } };
template<class X, class Y> struct P { static int f() { return 9; } };
template<class T, T N> struct P<Bytes<T, N>, T> { static int f() { return Tag<N>::c(); } };
template<class T, T N> struct P<_BitInt(N), T> { static int f() { return Tag<N>::c(); } };
template<class T, T N> struct P<Space<T, N>*, T> { static int f() { return Tag<N>::c(); } };
template<class T, T N> struct P<int(*)[N], T> { static int f() { return Tag<N>::c(); } };

typedef char e4 __attribute__((ext_vector_type(4)));
template<class T, T N> using Extended = char __attribute__((ext_vector_type(N)));
template<class V, class T> struct ExtMatch {};
template<class T, T N> struct ExtMatch<Extended<T, N>, T> { using type = decltype(N); };
static_assert(__is_same(ExtMatch<e4, uc>::type, uc));

typedef char c8 __attribute__((vector_size(8)));
template<class...> struct Types {};
template<auto...> struct Values {};
template<class, class> struct PackMatch {};
template<class T, T... Ns> struct PackMatch<T, Types<Bytes<T, Ns>...>> {
  using type = Values<Ns...>;
};
static_assert(__is_same(PackMatch<uc, Types<c4, c8>>::type, Values<(uc)4, (uc)8>));

int main() {
  int r = 0;
  r = r*10 + P<c4, uc>::f();           r = r*10 + Tag<(uc)4>::c();
  r = r*10 + P<_BitInt(6), short>::f(); r = r*10 + Tag<(short)6>::c();
  r = r*10 + P<as3*, uc>::f();          r = r*10 + Tag<(uc)3>::c();
  r = r*10 + P<int(*)[2], uc>::f();     r = r*10 + Tag<(uc)2>::c();
  __builtin_printf("%d\n", r);
}
