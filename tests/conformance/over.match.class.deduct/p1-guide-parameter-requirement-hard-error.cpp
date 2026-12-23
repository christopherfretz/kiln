// [over.match.class.deduct]/1: a requires-expression in the type of a
// constructor template's parameter is part of the guide's signature, which
// is formed with the enclosing argument: `Need<int>` is an error of its own
// there, as in both clangs. The same in the requires-clause of the head of a
// constructor template that an alias template's guide comes from.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 14:17 error "static assertion failed due to requirement 'sizeof(int) == 0'"
//@ diag: 14:17 error "static assertion failed due to requirement 'sizeof(long) == 0'"
struct Z {};
template <bool B> struct I {};
template <class T> struct Need {
  using type = T;
  static_assert(sizeof(T) == 0);
};
template <class T> struct S {
  template <class U> struct G {
    template <class V>
    G(U, V, I<requires { typename U::x; typename Need<T>::type; }> * = 0) {}
    G(U) {}
  };
};
S<int>::G g(Z{});

template <class T, class U> struct Box {
  Box(T, U) {}
  template <class V>
    requires requires { typename U::x; typename Need<T>::type; }
  Box(U, V *) {}
};
template <class U> using LongBox = Box<long, U>;
LongBox b(1L, Z{});
