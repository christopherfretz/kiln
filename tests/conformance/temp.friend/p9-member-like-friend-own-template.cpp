// [temp.friend]/9: a friend template constrained on a parameter of the
// enclosing class template is no declaration of the namespace's template
// with an equal head. So a call that finds both is ambiguous, in either
// order of the two, and only a second definition of the namespace's is a
// redefinition. clang 19 and 22 agree (WP-6030).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 28:9 error "call to 'after' is ambiguous"
//@ diag: 20:32 note "candidate function"
//@ diag: 27:23 note "candidate function"
//@ diag: 30:9 error "call to 'before' is ambiguous"
//@ diag: 21:32 note "candidate function"
//@ diag: 24:23 note "candidate function"
//@ diag: 33:23 error "redefinition of 'twice'"
//@ diag: 32:23 note "previous definition is here"
template <class T, int N> concept S = sizeof(T) >= N;

template <int N> struct A {
  template <S<N> T> friend int after(T, A) { return 1; }
  template <S<N> T> friend int before(T, A) { return 1; }
  template <S<N> T> friend int twice(T, A) { return 1; }
};
template <S<1> T> int before(T, A<1>);
A<1> a;

template <S<1> T> int after(T, A<1>) { return 2; }
int u = after(0, a);

int v = before(0, a);

template <S<1> T> int twice(T, A<1>) { return 2; }
template <S<1> T> int twice(T, A<1>) { return 3; }
