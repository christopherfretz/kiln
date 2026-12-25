// The computed exception specification instantiates the specification and the
// default member initializers of every subobject ([except.spec]/7-8), also
// after a subobject whose function may throw, so an error in a later one is
// reported (WP-5829).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 26:19 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 28:44 note "in instantiation of exception specification for 'Spec' requested here"
//@ diag: 29:21 note "in evaluation of exception specification for 'A<int>::A' needed here"
//@ diag: 32:11 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 31:27 note "in instantiation of default member initializer 'Init<int>::i' requested here"
//@ diag: 34:44 note "in evaluation of exception specification for 'Init<int>::Init' needed here"
//@ diag: 35:21 note "in evaluation of exception specification for 'C<int>::C' needed here"
//@ diag: 39:20 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 41:43 note "in instantiation of exception specification for '~Dtor' requested here"
//@ diag: 41:27 note "in evaluation of exception specification for 'D<int>::~D' needed here"
//@ diag: 42:22 note "in instantiation of template class 'D<int>' requested here"
//@ diag: 46:19 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 48:39 note "in instantiation of exception specification for 'Last' requested here"
//@ diag: 49:21 note "in evaluation of exception specification for 'L<int>::L' needed here"

struct P { P() noexcept(false); };

template <class T> struct Spec {
  Spec() noexcept(T::no);
};
template <class T> struct A { P p; Spec<T> s; };
using RA = decltype(A<int>());

template <class T> struct Init {
  int i = T::no;
};
template <class T> struct C { P p; Init<T> s; };
using RC = decltype(C<int>());

struct V { virtual ~V() noexcept(false); };
template <class T> struct Dtor {
  ~Dtor() noexcept(T::no);
};
template <class T> struct D : V { Dtor<T> d; };
void f(D<int> *d) { d->~D(); }

// The member that may throw last: reported before, too.
template <class T> struct Last {
  Last() noexcept(T::no);
};
template <class T> struct L { Last<T> s; P p; };
using RL = decltype(L<int>());
