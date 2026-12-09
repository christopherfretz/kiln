// [class.member.lookup]/6: non-static member function templates, mixed static
// and non-static overload sets, and static member function templates declared
// in distinct base classes remain ambiguous across multiple base-class
// subobjects.
//@ verify

struct A {
  template <class T>
  int ns(T) { return 1; } // expected-note 4 {{member found by ambiguous name lookup}}
};
struct B1 : A {};
struct B2 : A {};
struct D : B1, B2 {
  int f() { return ns(1); } // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
};

int use_d(D& d) {
  int a = d.ns(1);     // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
  int b = (&d)->ns(1); // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
  int c = D::ns(1);    // expected-error {{non-static member 'ns' found in multiple base-class subobjects of type 'A':}}
  return a + b + c;
}

// Mixed static + non-static overload sets in the same diamond remain ambiguous
// because not every declaration in the lookup set is a static member.
struct M1 {
  template <class T>
  int mix1(T) { return 2; } // expected-note 3 {{member found by ambiguous name lookup}}
  static int mix1(int) { return 1; }
};
struct M1B1 : M1 {};
struct M1B2 : M1 {};
struct M1D : M1B1, M1B2 {
  int f() { return mix1(1); } // expected-error {{non-static member 'mix1' found in multiple base-class subobjects of type 'M1':}}
};

int use_m1(M1D& d) {
  int a = M1D::mix1(1); // expected-error {{non-static member 'mix1' found in multiple base-class subobjects of type 'M1':}}
  int b = d.mix1(1.5);  // expected-error {{non-static member 'mix1' found in multiple base-class subobjects of type 'M1':}}
  return a + b;
}

struct M2 {
  template <class T>
  static int mix2(T) { return 1; } // expected-note 3 {{member found by ambiguous name lookup}}
  int mix2(int) { return 2; }
};
struct M2B1 : M2 {};
struct M2B2 : M2 {};
struct M2D : M2B1, M2B2 {
  int f() { return mix2(1); } // expected-error {{non-static member 'mix2' found in multiple base-class subobjects of type 'M2':}}
};

int use_m2(M2D& d) {
  int a = M2D::mix2(1); // expected-error {{non-static member 'mix2' found in multiple base-class subobjects of type 'M2':}}
  int b = d.mix2(1);    // expected-error {{non-static member 'mix2' found in multiple base-class subobjects of type 'M2':}}
  return a + b;
}

// Distinct base classes declaring static member function templates of the same
// name are still ambiguous ("multiple base classes of different types").
struct A1 {
  template <class T>
  static int k(T) { return 1; } // expected-note 4 {{member found by ambiguous name lookup}}
};
struct A2 {
  template <class T>
  static int k(T) { return 2; } // expected-note 4 {{member found by ambiguous name lookup}}
};
struct D2 : A1, A2 {
  int f() { return k(1); } // expected-error {{member 'k' found in multiple base classes of different types}}
};

int use_d2(D2& d) {
  int a = D2::k(1);    // expected-error {{member 'k' found in multiple base classes of different types}}
  int b = d.k(1);      // expected-error {{member 'k' found in multiple base classes of different types}}
  int c = (&d)->k(1);  // expected-error {{member 'k' found in multiple base classes of different types}}
  return a + b + c;
}

// Non-static member function template in a class template diamond.
template <class U>
struct TA {
  template <class T>
  int tns(T) { return 1; } // expected-note 3 {{member found by ambiguous name lookup}}
};
template <class U>
struct TB1 : TA<U> {};
template <class U>
struct TB2 : TA<U> {};
template <class U>
struct TD : TB1<U>, TB2<U> {
  int f() { return this->tns(1); } // expected-error {{non-static member 'tns' found in multiple base-class subobjects of type 'TA<int>':}}
};

int use_td(TD<int>& td) {
  int a = td.tns(1);     // expected-error {{non-static member 'tns' found in multiple base-class subobjects of type 'TA<int>':}}
  int b = (&td)->tns(1); // expected-error {{non-static member 'tns' found in multiple base-class subobjects of type 'TA<int>':}}
  int c = td.f();        // expected-note {{in instantiation of member function 'TD<int>::f' requested here}}
  return a + b + c;
}
