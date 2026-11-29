// [temp.over.link]/6, [temp.friend]/1, [dcl.meaning]/1: a qualified friend
// function template inside a class template whose template-head has a
// requires-clause the target member function template lacks does not match any
// declaration at instantiation — for a dependent qualifier (`A<V>::g`), an
// implicit specialization with `template<>` (`template<> template<class U>
// requires C<U> friend void A2<int>::g(U);`), and an explicit specialization
// (`E<int>::g`). kiln and g++ (14 / 16) reject all three; clang 19 and 22
// accept them (silently for `A<V>::g` and `E<int>::g`, and with
// `-Wunsupported-friend` for the `template<>` form) even though they reject
// the non-template form.
//@ expect: compile-fail
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 accept constrained qualified friend function templates in class templates against unconstrained members
//@ strict-diags
//@ diag: 39:54 error "friend declaration of 'g' does not match any declaration in 'A<int>'"
//@ diag: 50:11 note "in instantiation of template class 'SDep<int>' requested here"
//@ diag: 43:69 error "friend declaration of 'g' does not match any declaration in 'A2<int>'"
//@ diag: 51:16 note "in instantiation of template class 'SExplHead<int>' requested here"
//@ diag: 47:56 error "friend declaration of 'g' does not match any declaration in 'E<int>'"
//@ diag: 52:16 note "in instantiation of template class 'SExplSpec<int>' requested here"
template <class T> concept C = sizeof(T) == 4;

template <class T> struct A {
  template <class U> void g(U);
};

template <class T> struct A2 {
  template <class U> void g(U);
};

template <class T> struct E {
  template <class U> void g(U);
};
template <> struct E<int> {
  template <class U> void g(U);
};

template <class V> struct SDep {
  template <class U> requires C<U> friend void A<V>::g(U);
};

template <class V> struct SExplHead {
  template <> template <class U> requires C<U> friend void A2<int>::g(U);
};

template <class V> struct SExplSpec {
  template <class U> requires C<U> friend void E<int>::g(U);
};

SDep<int> s1;
SExplHead<int> s2;
SExplSpec<int> s3;
