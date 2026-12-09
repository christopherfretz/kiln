// [class.member.lookup]/6, [dcl.fct]/7, [temp.names]/3: C++23 explicit-object
// member function templates are non-static member functions, so lookup through
// multiple non-virtual base-class subobjects of the same type (or mixed with
// static overloads, or across distinct base classes) remains ambiguous.
//@ verify
//@ args: -std=c++23 -ferror-limit=0

struct EO {
  template<class Self>
  int h(this Self&&) { return 1; } // expected-note 9 {{member found by ambiguous name lookup}}
};
struct EOB1 : EO {};
struct EOB2 : EO {};
struct EOD : EOB1, EOB2 {
  int f() { return h(); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
};

int test_eo_dot(EOD& d) { return d.h(); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
int test_eo_arrow(EOD& d) { return (&d)->h(); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
int test_eo_dot_tid(EOD& d) { return d.h<EOD&>(); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
int test_eo_arrow_tid(EOD& d) { return (&d)->h<EOD&>(); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
int test_eo_tpl_kw(EOD& d) { return d.template h<EOD&>(); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
int test_eo_qual(EOD& d) { return EOD::h(d); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
int test_eo_qual_tid(EOD& d) { return EOD::h<EOD&>(d); } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}
auto test_eo_addr() { return &EOD::h<EOD&>; } // expected-error {{non-static member 'h' found in multiple base-class subobjects of type 'EO':}}

// Mixed static + explicit-object member function template in the same diamond.
struct EOM {
  template<class Self>
  int m(this Self&&) { return 1; } // expected-note 4 {{member found by ambiguous name lookup}}
  static int m(int) { return 2; }
};
struct EOMB1 : EOM {};
struct EOMB2 : EOM {};
struct EOMD : EOMB1, EOMB2 {};

int test_eom_qual() { return EOMD::m(1); } // expected-error {{non-static member 'm' found in multiple base-class subobjects of type 'EOM':}}
int test_eom_dot(EOMD& d) { return d.m(); } // expected-error {{non-static member 'm' found in multiple base-class subobjects of type 'EOM':}}
int test_eom_dot_tid(EOMD& d) { return d.m<EOMD&>(); } // expected-error {{non-static member 'm' found in multiple base-class subobjects of type 'EOM':}}
int test_eom_qual_tid(EOMD& d) { return EOMD::m<EOMD&>(d); } // expected-error {{non-static member 'm' found in multiple base-class subobjects of type 'EOM':}}

// Distinct base classes declaring explicit-object member function templates.
struct EO1 {
  template<class Self>
  int k(this Self&&) { return 1; } // expected-note 3 {{member found by ambiguous name lookup}}
};
struct EO2 {
  template<class Self>
  int k(this Self&&, int) { return 2; } // expected-note 3 {{member found by ambiguous name lookup}}
};
struct EOD2 : EO1, EO2 {};

int test_eo2_dot(EOD2& d) { return d.k(); } // expected-error {{member 'k' found in multiple base classes of different types}}
int test_eo2_dot_tid(EOD2& d) { return d.k<EOD2&>(); } // expected-error {{member 'k' found in multiple base classes of different types}}
int test_eo2_qual_tid(EOD2& d) { return EOD2::k<EOD2&>(d); } // expected-error {{member 'k' found in multiple base classes of different types}}

// Class template diamond with an explicit-object member function template.
template<class U>
struct TEO {
  template<class Self>
  int th(this Self&&) { return 1; } // expected-note 5 {{member found by ambiguous name lookup}}
};
template<class U>
struct TEOB1 : TEO<U> {};
template<class U>
struct TEOB2 : TEO<U> {};
template<class U>
struct TEOD : TEOB1<U>, TEOB2<U> {
  int f() { return this->th(); } // expected-error {{non-static member 'th' found in multiple base-class subobjects of type 'TEO<int>':}}
};

int test_teo(TEOD<int>& d) {
  int a = d.th(); // expected-error {{non-static member 'th' found in multiple base-class subobjects of type 'TEO<int>':}}
  int b = (&d)->th(); // expected-error {{non-static member 'th' found in multiple base-class subobjects of type 'TEO<int>':}}
  int c = d.th<TEOD<int>&>(); // expected-error {{non-static member 'th' found in multiple base-class subobjects of type 'TEO<int>':}}
  int e = TEOD<int>::th<TEOD<int>&>(d); // expected-error {{non-static member 'th' found in multiple base-class subobjects of type 'TEO<int>':}}
  int g = d.f(); // expected-note {{in instantiation of member function 'TEOD<int>::f' requested here}}
  return a + b + c + e + g;
}
