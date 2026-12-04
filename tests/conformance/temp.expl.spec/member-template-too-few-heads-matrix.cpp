// [temp.expl.spec]/17 (WP-4070): the template-id needs its own head.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 20:28 error "template specialization requires 'template<>'"
//@ diag: 21:25 error "template specialization requires 'template<>'"
//@ diag: 22:26 error "template specialization requires 'template<>'"
//@ diag: 29:49 error "template specialization requires 'template<>'"
//@ diag: 30:46 error "template specialization requires 'template<>'"
//@ diag: 31:41 error "template specialization requires 'template<>'"
//@ diag: 31:41 error "template specialization requires 'template<>'"
//@ diag: 32:38 error "template specialization requires 'template<>'"
//@ diag: 32:38 error "template specialization requires 'template<>'"

template<class T> struct O {
  template<class U> struct I {};
  template<class U> static int v;
  template<class U> static void f(U) {}
};
template<> struct O<char>::I<short> {};
template<> int O<char>::v<long> = 1;
template<> void O<char>::f<long>(long);
template<class T> struct N {
  template<class U> struct M {
    template<class V> struct I {};
    template<class V> static int v;
  };
};
template<> template<> struct N<char>::M<short>::I<long> {};
template<> template<> int N<char>::M<short>::v<long> = 1;
template<> struct N<long>::M<unsigned>::I<char> {};
template<> int N<long>::M<unsigned>::v<char> = 1;
