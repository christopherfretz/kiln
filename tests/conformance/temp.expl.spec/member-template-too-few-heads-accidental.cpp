// [temp.expl.spec]/17 (WP-4070): the template-id needs its own head.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 14:28 error "template specialization requires 'template<>'"
//@ diag: 15:25 error "template specialization requires 'template<>'"

template<class T> struct A {
  template<class U> struct I {};
  template<class U> static constexpr int v = 1;
  template<> constexpr int v<int> = 2;
  template<class U> static int w;
};
template<> struct A<char>::I<short> {};
template<> int A<long>::w<short> = 3;
