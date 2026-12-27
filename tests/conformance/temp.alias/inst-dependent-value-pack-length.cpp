// [temp.variadic] (WP-6382): an empty inner pack still has to match the
// outer pack in a reference's written arguments or qualifier. Clang names
// both packs. Kiln reports the outer length and names the inner pack.
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang<22
//@ strict-diags
//@ skip(clang): clang names both packs in the length diagnostic
//@ diag: 27:17 error "pack expansion contains parameter pack 'U' that has a different length (2 vs. 0) from outer parameter packs"
//@ diag: 36:18 note "in instantiation of function template specialization 'O<A, B>::g<>' requested here"
//@ diag: 30:17 error "pack expansion contains parameter pack 'U' that has a different length (2 vs. 0) from outer parameter packs"
//@ diag: 37:18 note "in instantiation of function template specialization 'O<A, B>::h<>' requested here"
//@ diag: 33:17 error "pack expansion contains parameter pack 'U' that has a different length (2 vs. 0) from outer parameter packs"
//@ diag: 38:18 note "in instantiation of function template specialization 'O<A, B>::j<>' requested here"
template <class> int fc() { return 1; }
template <class> struct XS { static int m() { return 1; } };
template <class> int value = 1;
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool Q, class X, class Y> using Ct = typename C<Q, X, Y>::type;
struct A { int x; };
struct B { int x; };
#define ARG Ct<sizeof(V<decltype(T::x)> *) == sizeof(void *), A, B>
template <class... T> struct O {
  template <class... U> static int g() {
    return (0 + ... + (fc<ARG>() + sizeof(U)));
  }
  template <class... U> static int h() {
    return (0 + ... + (XS<ARG>::m() + sizeof(U)));
  }
  template <class... U> static int j() {
    return (0 + ... + (value<ARG> + sizeof(U)));
  }
};
int a = O<A, B>::g<>();
int b = O<A, B>::h<>();
int c = O<A, B>::j<>();
