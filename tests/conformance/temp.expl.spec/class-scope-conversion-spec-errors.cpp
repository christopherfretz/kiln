// [temp.expl.spec]/2 (CWG 727): class-scope explicit specializations of
// conversion functions look up member templates by exact conversion name
// (matching clang), so `template<> operator int()` does not match
// `template<class U> operator U()` in either a non-template class or a class
// template. Unmatched class-scope constructor/destructor/assignment explicit
// specializations and unmatched out-of-line conversion specializations are
// likewise diagnosed.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:15 error "no function template matches function template specialization 'operator int'"
//@ diag: 35:15 error "no candidate function template was found for dependent member function template specialization"
//@ diag: 45:15 error "no function template matches function template specialization 'NoTmpl'"
//@ diag: 46:15 error "no function template matches function template specialization '~NoTmpl'"
//@ diag: 51:15 error "no candidate function template was found for dependent member function template specialization"
//@ diag: 50:3 note "candidate ignored: not a function template"
//@ diag: 52:15 error "no candidate function template was found for dependent member function template specialization"
//@ diag: 56:20 error "no function template matches function template specialization 'operator int'"
struct K {
  template <class U> K(U) {}
  template <> K(int) {}
  template <class U> operator U() const { return U(); }
  template <> operator int() const { return 3; }
};
void use() {
  K k(1);
  int x = k;
  (void)x;
}

template <class T> struct KT {
  template <class U> KT(U) {}
  template <> KT(int) {}
  template <class U> operator U() const { return U(); }
  template <> operator long() const { return 3; }
};
void use2() {
  KT<int> k(1);
  long y = k;
  (void)y;
}

struct NoTmpl {
  NoTmpl(int) {}
  template <> NoTmpl(int) {}
  template <> ~NoTmpl() {}
};

template <class T> struct NoTmplT {
  NoTmplT(int) {}
  template <> NoTmplT(int) {}
  template <> ~NoTmplT() {}
};

struct Empty {};
template <> Empty::operator int() const { return 0; }
