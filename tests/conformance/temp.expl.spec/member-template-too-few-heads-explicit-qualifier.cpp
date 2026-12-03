// [temp.expl.spec]/17 (WP-4070): the template-id needs its own head.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 19:38 error "template specialization requires 'template<>'"
//@ diag: 20:45 error "template specialization requires 'template<>'"

template<class T> struct X {};
template<> struct X<char> {
  template<class U> struct M {
    template<class V> struct I {};
    template<class V> static constexpr int v = 0;
  };
  template<class U> struct I {};
  template<class U> static int v;
};
template<> struct X<char>::I<short> {};
template<> int X<char>::v<long> = 1;
template<> struct X<char>::M<short>::I<long> { using found = int; };
template<> constexpr int X<char>::M<short>::v<long> = 2;
X<char>::M<short>::I<long>::found recovered;
static_assert(X<char>::M<short>::v<long> == 2);
