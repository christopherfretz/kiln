// [temp.explicit]/10, [class.static.data]/3: a non-inline static const data
// member with an in-class initializer is only a declaration, not a definition.
// Explicitly instantiating the enclosing class template does not mark it as
// explicitly instantiated, so a subsequent explicit instantiation of the
// member reports an undefined static data member rather than a duplicate
// explicit instantiation (WP-3954).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 18:28 error "explicit instantiation of undefined static data member 'ci' of class template 'A<int>'"
//@ diag: 15:20 note "explicit instantiation refers here"

template <class T>
struct A {
  static const int ci = 3;
};
template struct A<int>;
template const int A<int>::ci;
