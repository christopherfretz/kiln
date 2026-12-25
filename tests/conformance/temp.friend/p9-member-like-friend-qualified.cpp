// [temp.friend]/9, [temp.mem.friend]: a friend template constrained on a
// parameter of the enclosing class template is a template of its own, so
// the qualified name of another friend declaration does not find it
// (WP-6030). clang 19 and 22 agree.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 16:34 error "friend declaration of 'g' does not match any declaration in the global namespace"
template <class T, int N> concept S = sizeof(T) >= N;
template <int N> struct A {
  template <S<N> T> friend int g(T, A) { return 1; }
  template <class T> friend int h(T, A) { return 1; }
};
A<1> a;
struct B {
  template <S<1> T> friend int ::g(T, A<1>);
  // One that names no parameter of the class is the namespace's.
  template <class T> friend int ::h(T, A<1>);
};
