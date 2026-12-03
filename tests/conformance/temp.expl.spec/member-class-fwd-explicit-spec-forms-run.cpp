// [temp.expl.spec]/1, /5, /16: additional forms of member class explicit
// specializations and lookup into their members and member templates:
// - forward declaration + later out-of-line definition of `O<int>::Regular`
// - out-of-line primary definition `template<class T> struct O<T>::Regular`
//   alongside explicit specialization `template<> struct O<int>::Regular`
// - multi-level nesting `O<T>::Mid::Regular`
// - complex type args (`const int*`) and non-type expression args (`1 + 2`)
// - conflicting member kinds between primary pattern and explicit spec
// - distinct member kinds across two specializations (`O<int>` vs `O<double>`)
// - partial specialization of enclosing class template (`O<T*>`)
// - explicit specialization of enclosing class template (`O<int>`)
// - out-of-line member definitions on the explicit member class specialization.
// WP-4103.
//@ std: c++20
//@ expect: run
//@ exit: 0

// A. Forward declaration + later definition of explicit member class spec,
//    plus out-of-line primary definition for other specializations.
template<class T> struct A {
  struct Regular;
};

template<> struct A<int>::Regular;

template<class T> struct A<T>::Regular {
  int from_primary = 11;
};

template<> struct A<int>::Regular {
  struct Nested;
  static int sf();
  template<class U> struct New;
};

struct A<int>::Regular::Nested {
  int v = 23;
  int get() const;
};
int A<int>::Regular::Nested::get() const { return v; }
int A<int>::Regular::sf() { return 29; }
template<class U> struct A<int>::Regular::New {
  int tag = static_cast<int>(sizeof(U));
};
template<> struct A<int>::Regular::New<short> {
  int tag = 88;
};

// B. Multi-level nesting `B<T>::Mid::Regular`.
template<class T> struct B {
  struct Mid {
    struct Regular;
  };
};
template<> struct B<int>::Mid::Regular {
  template<class U> struct New {
    int v = 31;
  };
};
template<> struct B<int>::Mid::Regular::New<short> {
  int v = 67;
};

// C. Complex type arg (`const int*`) and non-type expression arg (`1 + 2`).
template<class T> struct C {
  struct Regular;
};
template<> struct C<const int*>::Regular {
  template<class U> struct New {
    int v = 41;
  };
};
template<> struct C<const int*>::Regular::New<short> {
  int v = 43;
};

template<int N> struct D {
  struct Regular;
};
template<> struct D<3>::Regular {
  template<class U> struct New {
    int v = 5;
  };
};
template<> struct D<1 + 2>::Regular::New<short> {
  int v = 73;
};
int accept_d(D<1 + 2>::Regular::New<short> x) { return x.v; }

// D. Conflicting member kinds between primary pattern and explicit spec, and
//    between two specializations (`E<int>` vs `E<double>`).
template<class T> struct E {
  struct Regular {
    static inline int New = 1;
    static inline int Nested = 2;
  };
};
template<> struct E<int>::Regular {
  template<class U> struct New {
    int v = 61;
  };
  struct Nested {
    int v = 63;
  };
};
template<> struct E<double>::Regular {
  static inline int New = 3;
};

// E. Partial specialization of enclosing class template.
template<class T> struct F {
  struct Regular;
};
template<class T> struct F<T*> {
  struct Regular {
    template<class U> struct New {
      int v = 71;
    };
  };
};

// F. Explicit specialization of enclosing class template itself.
template<class T> struct G {
  struct Regular;
};
template<> struct G<int> {
  struct Regular {
    struct Nested {
      int v = 79;
    };
    template<class U> struct New {
      int v = 81;
    };
  };
};
template<> struct G<int>::Regular::New<short> {
  int v = 83;
};

int main() {
  // A
  A<double>::Regular ar_prim{};
  A<int>::Regular::Nested an{};
  A<int>::Regular::New<short> ans{};
  A<int>::Regular::New<char> anc{};
  if (ar_prim.from_primary != 11) return 1;
  if (an.get() != 23 || A<int>::Regular::sf() != 29) return 2;
  if (ans.tag != 88 || anc.tag != 1) return 3;

  // B
  B<int>::Mid::Regular::New<short> bn{};
  B<int>::Mid::Regular::New<int> bn2{};
  if (bn.v != 67 || bn2.v != 31) return 4;

  // C & D
  C<const int*>::Regular::New<short> cn{};
  if (cn.v != 43) return 5;
  D<1 + 2>::Regular::New<short> dn{};
  if (accept_d(dn) != 73) return 6;

  // E
  E<int>::Regular::New<short> en{};
  E<int>::Regular::Nested enest{};
  int cmp = E<double>::Regular::New < 5;
  if (en.v != 61 || enest.v != 63 || cmp != 1) return 7;
  if (sizeof(E<int>::Regular::Nested) != sizeof(int)) return 8;
  if (E<int>::Regular::Nested{}.v != 63) return 9;

  // F
  F<int*>::Regular::New<short> fn{};
  if (fn.v != 71) return 10;

  // G
  G<int>::Regular::New<short> gn{};
  if (gn.v != 83 || G<int>::Regular::Nested{}.v != 79) return 11;

  return 0;
}
