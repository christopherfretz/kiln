// [temp.over.link]/6, [temp.friend]/1, [dcl.meaning]/1: a qualified friend
// function template in a non-template class whose template-head has a
// requires-clause the target member function template lacks (both a non-template
// class qualifier `A::g` and an implicit-specialization qualifier `AT<int>::g`
// with `template<>`) does not match any declaration. kiln, clang 19, clang 22,
// and g++ all diagnose this.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:51 error "friend declaration of 'g' does not match any declaration in 'A'"
//@ diag: 25:69 error "friend declaration of 'g' does not match any declaration in 'AT<int>'"
template <class T> concept C = sizeof(T) == 4;

struct A {
  template <class U> void g(U);
};

template <class T> struct AT {
  template <class U> void g(U);
};

struct S {
  // Non-template class qualifier with extra requires-clause.
  template <class U> requires C<U> friend void A::g(U);
  // Implicit specialization qualifier with `template<>` and extra requires-clause.
  template <> template <class U> requires C<U> friend void AT<int>::g(U);
};
