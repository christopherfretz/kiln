// WP-4583, [temp.func.order], [temp.deduct.type]
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc

template<class T, T N> char choose(int (&)[N], T);
template<class T, unsigned long N> long choose(int (&)[N], T);

int a1[1], a2[2], a3[3], a255[255], a256[256], a300[300];
static_assert(__is_same(decltype(choose(a3, (unsigned char)0)), char));
static_assert(__is_same(decltype(choose(a300, (unsigned char)0)), long));
static_assert(__is_same(decltype(choose(a3, 0ul)), char));
static_assert(__is_same(decltype(choose(a1, false)), char));
static_assert(__is_same(decltype(choose(a2, false)), long));
static_assert(__is_same(decltype(choose(a255, (unsigned char)0)), char));
static_assert(__is_same(decltype(choose(a256, (unsigned char)0)), long));

namespace Reversed {
  template<class T, unsigned long N> long choose(T, int (&)[N]);
  template<class T, T N> char choose(T, int (&)[N]);
  static_assert(__is_same(decltype(choose((unsigned char)0, a3)), char));
  static_assert(__is_same(decltype(choose((unsigned char)0, a300)), long));
}

namespace Aliased {
  template<class T> using Identity = T;
  template<class T, unsigned long N> long choose(int (&)[N], T);
  template<class T, Identity<T> N> char choose(int (&)[N], T);
  static_assert(__is_same(decltype(choose(a3, (unsigned char)0)), char));
}

namespace Fixed {
  template<class T, int N> char choose(int (&)[N], T);
  template<class T, unsigned long N> long choose(int (&)[N], T);
  template<class T> concept Callable = requires(T value, int (&arr)[3]) { choose(arr, value); };
  static_assert(!Callable<unsigned char>);
}

namespace Packed {
  template<class T, T... N> char choose(T, int (&...values)[N]);
  template<class T, unsigned long... N> long choose(T, int (&...values)[N]);
  static_assert(__is_same(decltype(choose((unsigned char)0, a3, a255)), char));
  static_assert(__is_same(decltype(choose((unsigned char)0, a3, a300)), long));
}
