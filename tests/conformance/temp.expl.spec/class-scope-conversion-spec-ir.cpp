// [temp.expl.spec]/2 (CWG 727): accepted class-scope explicit specializations
// of constructor and same-name conversion-function templates (in both
// non-template classes and class templates) and out-of-line conversion-function
// template specializations match clang's mangling and IR linkage.
//@ std: c++20
//@ expect: ir
struct K {
  template <class U> K(U) {}
  template <> K(int) {}
  template <int N = 0> operator int() const { return N; }
  template <> operator int() const { return 3; }
};

template <class T> struct KT {
  template <class U> KT(U) {}
  template <> KT(int) {}
  template <int N = 0> operator int() const { return N; }
  template <> operator int() const { return 3; }
};

struct Out {
  template <class U> operator U() const { return U(); }
};
template <> Out::operator int() const { return 3; }

int use() {
  K k(1);
  K k2(1.0);
  KT<double> kt(1);
  KT<double> kt2(1.0);
  Out o;
  return int(k) + int(k2) + int(kt) + int(kt2) + int(o) + int(double(o));
}
