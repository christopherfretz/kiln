// [temp.expl.spec]/7: explicit specialization of a destructor, constructor,
// conversion function, or `operator=` after explicit instantiation (and after
// implicit instantiation for non-destructors) matches clang's diagnostics.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 38:21 error "explicit specialization of '~B' after instantiation"
//@ diag: 37:24 note "explicit instantiation first required here"
//@ diag: 42:21 error "redefinition of '~C'"
//@ diag: 40:31 note "previous definition is here"
//@ diag: 46:21 error "explicit specialization of '~D' after instantiation"
//@ diag: 45:24 note "explicit instantiation first required here"
//@ diag: 50:21 error "explicit specialization of 'F' after instantiation"
//@ diag: 49:24 note "explicit instantiation first required here"
//@ diag: 54:21 error "explicit specialization of 'G' after instantiation"
//@ diag: 53:17 note "explicit instantiation first required here"
//@ diag: 58:22 error "explicit specialization of 'G2' after instantiation"
//@ diag: 57:25 note "implicit instantiation first required here"
//@ diag: 62:21 error "explicit specialization of '~M' after instantiation"
//@ diag: 61:24 note "explicit instantiation first required here"
//@ diag: 66:21 error "explicit specialization of '~N' after instantiation"
//@ diag: 65:17 note "explicit instantiation first required here"
//@ diag: 70:21 error "explicit specialization of '~V' after instantiation"
//@ diag: 69:25 note "explicit instantiation first required here"
//@ diag: 74:21 error "explicit specialization of 'operator int' after instantiation"
//@ diag: 73:24 note "explicit instantiation first required here"
//@ diag: 78:22 error "explicit specialization of 'operator int' after instantiation"
//@ diag: 77:17 note "explicit instantiation first required here"
//@ diag: 82:29 error "explicit specialization of 'operator=' after instantiation"
//@ diag: 81:24 note "explicit instantiation first required here"
//@ diag: 86:31 error "explicit specialization of 'operator=' after instantiation"
//@ diag: 85:17 note "explicit instantiation first required here"
template <class T> struct B {
  B(int) {}
  ~B() {}
};
extern template struct B<int>;
template <> B<int>::~B() {}

template <class T> struct C { ~C() {} };
template struct C<int>;
template <> C<int>::~C() {}

template <class T> struct D { ~D() {} };
extern template struct D<int>;
template <> D<int>::~D();

template <class T> struct F { F(int) {} };
extern template struct F<int>;
template <> F<int>::F(int) {}

template <class T> struct G { G(int) {} };
template struct G<int>;
template <> G<int>::G(int) {}

template <class T> struct G2 { G2(int) {} };
void use_g2() { G2<int> g(1); }
template <> G2<int>::G2(int) {}

template <class T> struct M { ~M() = default; };
extern template struct M<int>;
template <> M<int>::~M() {}

template <class T> struct N { ~N() = default; };
template struct N<int>;
template <> N<int>::~N() {}

template <class T> struct V { ~V() {} };
extern template V<int>::~V();
template <> V<int>::~V() {}

template <class T> struct H { operator int() { return 0; } };
extern template struct H<int>;
template <> H<int>::operator int() { return 1; }

template <class T> struct H2 { operator int() { return 0; } };
template struct H2<int>;
template <> H2<int>::operator int() { return 1; }

template <class T> struct A { A &operator=(int) { return *this; } };
extern template struct A<int>;
template <> A<int> &A<int>::operator=(int) { return *this; }

template <class T> struct A2 { A2 &operator=(int) { return *this; } };
template struct A2<int>;
template <> A2<int> &A2<int>::operator=(int) { return *this; }
