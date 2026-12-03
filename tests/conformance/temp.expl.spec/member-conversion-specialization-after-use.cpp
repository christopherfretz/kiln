// [temp.expl.spec]/7: a conversion function's definition is instantiated at its use.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:20 error "explicit specialization of 'operator int' after instantiation"
//@ diag: 14:28 note "implicit instantiation first required here"
//@ diag: 17:25 error "explicit specialization of 'f' after instantiation"
//@ diag: 16:40 note "implicit instantiation first required here"

template<class T> struct C {
  int v;
  operator int() const { return v; }
  int f() { return v; }
};
int use(C<int> c) { return c; }
template<> C<int>::operator int() const { return 7; }
int ordinary_use(C<long> c) { return c.f(); }
template<> int C<long>::f() { return 8; }

// A runtime destructor call can precede the specialization while its body is deferred.
template<class T> struct D { ~D() {} };
void early() { D<int> d; }
template<> D<int>::~D() {}
