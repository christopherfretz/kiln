// [temp.expl.spec]/16–17 (WP-4070): the qualified class and variable
// specializations have the headers for their implicit qualifiers and
// their own template-ids. An explicit class specialization takes none.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template<class T> struct O {
  template<class U> struct I { static constexpr int value = 1; };
  struct Plain {};
  static int n;
  template<class U> static constexpr int v = 2;
  template<class U> static constexpr int f(U) { return 3; }
  template<> struct I<int> { static constexpr int value = 4; };
  template<class U> struct N {
    template<class V> struct M { static constexpr int value = 5; };
    template<class V> static constexpr int w = 6;
  };
};
template<class T> template<class U> struct O<T>::I<U*> { static constexpr int value = 14; };
template<class T> template<class U> constexpr int O<T>::v<U*> = 15;
template<> struct O<char>::Plain { static constexpr int value = 16; };
template<> int O<char>::n = 17;
template<> template<> struct O<char>::I<short> { static constexpr int value = 7; };
template<> template<> constexpr int O<char>::v<long> = 8;
template<> template<> constexpr int O<char>::f<long>(long) { return 9; }
template<> template<> template<> struct O<char>::N<short>::M<long> {
  static constexpr int value = 10;
};
template<> template<> template<> constexpr int O<char>::N<short>::w<long> = 11;

template<> struct O<bool> {
  template<class U> struct I {};
  template<class U> static int v;
};
template<> struct O<bool>::I<short> { static constexpr int value = 12; };
template<> int O<bool>::v<long> = 13;


template<class T> struct InClass {
  template<class U> static constexpr int v = 1;
  template<> constexpr int v<int> = 2;
};
static_assert(InClass<char>::v<int> == 2 && InClass<char>::v<char> == 1);
static_assert(O<char>::Plain::value == 16);
static_assert(O<char>::I<short>::value == 7 && O<char>::I<int>::value == 4);
static_assert(O<char>::v<long> == 8 && O<char>::f(1L) == 9);
static_assert(O<char>::N<short>::M<long>::value == 10);
static_assert(O<char>::N<short>::w<long> == 11);
static_assert(O<bool>::I<short>::value == 12);
static_assert(O<char>::I<long*>::value == 14 && O<char>::v<long*> == 15);
