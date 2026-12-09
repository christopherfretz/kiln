// [over.call.func], [over.over], [basic.lookup.argdep]:
// Negative controls for calls through unary `&` of an overload set or function
// template name: ADL is suppressed through `&`, non-static implicit-object
// member functions are not callable via `(&S::mf)(...)` or `(&mf)(...)`,
// deduction/overload failures and ambiguities diagnose normally, dereferencing
// an overload set (`(*&f)(...)`) is ill-formed, and non-call uses (`auto p = &f`)
// remain unresolved.
//@ std: c++23
//@ verify

namespace N {
struct Tag {};
int adl_fn(Tag);
} // namespace N

int adl_fn(int);    // expected-note 2{{candidate function}}
int adl_fn(double); // expected-note 2{{candidate function}}

int no_adl(N::Tag s) {
  return (&adl_fn)(s); // expected-error {{no matching function for call to 'adl_fn'}}
}

template <class T> int no_adl_dep(T s) {
  return (&adl_fn)(s); // expected-error {{no matching function for call to 'adl_fn'}}
}
int inst_no_adl_dep(N::Tag s) {
  return no_adl_dep(s); // expected-note {{in instantiation of function template specialization}}
}

struct X {};
struct S {
  int mf(int);
  int mf(double);
  template <class T> int mft(T);
  static int mixed(int); // expected-note 2{{candidate function}}
  int mixed(X);

  int go() { return (&mf)(1); }       // expected-error {{no matching function for call to 'mf'}}
  int go_q() { return (&S::mf)(1); }  // expected-error {{no matching function for call to 'mf'}}
  int go_mix(X x) { return (&mixed)(x); } // expected-error {{no matching function for call to 'mixed'}}
};

int bad_qual_mf() { return (&S::mf)(1); }     // expected-error {{no matching function for call to 'mf'}}
int bad_qual_mft() { return (&S::mft)(1); }   // expected-error {{no matching function for call to 'mft'}}
int bad_qual_mft_tid() { return (&S::mft<int>)(1); } // expected-error {{no matching function for call to 'mft'}}
int bad_qual_mix(X x) { return (&S::mixed)(x); } // expected-error {{no matching function for call to 'mixed'}}

struct Single {
  int mf(int);
};
int bad_single_mf() { return (&Single::mf)(1); } // expected-error {{called object type 'int (Single::*)(int)' is not a function or function pointer}}

int f(int);    // expected-note {{candidate function}} expected-note {{possible target for call}}
int f(double); // expected-note {{candidate function}} expected-note {{possible target for call}}
template <class T> T t(T); // expected-note 0-1{{candidate function template not viable}}
int amb(long);   // expected-note {{candidate function}}
int amb(double); // expected-note {{candidate function}}

int bad_calls() {
  int a = (&f)("str");   // expected-error {{no matching function for call to 'f'}}
  int b = (&t)("a", 1);  // expected-error {{no matching function for call to 't'}}
  int c = (&amb)(0);     // expected-error {{call to 'amb' is ambiguous}}
  int d = (*&f)(1);      // expected-error {{reference to overloaded function could not be resolved}}
  auto p = &f;           // expected-error {{variable 'p' with type 'auto' has incompatible initializer of type '<overloaded function type>'}}
  return a + b + c + d;
}

int del(int) = delete; // expected-note {{candidate function has been explicitly deleted}}
int del(double);       // expected-note {{candidate function}}
int bad_del() { return (&del)(1); } // expected-error {{call to deleted function 'del'}}

template <class T> int delt(T) = delete; // expected-note {{candidate function [with T = int] has been explicitly deleted}}
int bad_delt() { return (&delt<int>)(1); } // expected-error {{call to deleted function 'delt'}}

consteval int ce(int x) { return x; }
consteval int ce(double) { return 2; }
int bad_ce(int x) { // expected-note {{declared here}}
  return (&ce)(x);  // expected-error {{call to consteval function 'ce' is not a constant expression}} expected-note {{function parameter 'x' with unknown value}}
}
