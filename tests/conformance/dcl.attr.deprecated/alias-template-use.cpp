// [dcl.attr.deprecated]/4, [temp.alias] (WP-4854):
// instantiating a deprecated alias template warns on the alias itself without
// warning on deprecated entities in its template-head or type-id.
//@ expect: compile-ok
//@ requires: clang<22
//@ strict-diags
//@ diag: 55:15 warning "'D' is deprecated"
//@ diag: 55:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 42:29 note "'D' has been explicitly marked deprecated here"
//@ diag: 65:3 warning "'A1' is deprecated"
//@ diag: 65:3 note "in instantiation of template type alias 'A1' requested here"
//@ diag: 45:30 note "'A1' has been explicitly marked deprecated here"
//@ diag: 66:3 warning "'A2' is deprecated"
//@ diag: 66:3 note "in instantiation of template type alias 'A2' requested here"
//@ diag: 46:30 note "'A2' has been explicitly marked deprecated here"
//@ diag: 67:3 warning "'A3' is deprecated"
//@ diag: 67:3 note "in instantiation of template type alias 'A3' requested here"
//@ diag: 47:30 note "'A3' has been explicitly marked deprecated here"
//@ diag: 68:3 warning "'A4' is deprecated"
//@ diag: 68:3 note "in instantiation of template type alias 'A4' requested here"
//@ diag: 48:36 note "'A4' has been explicitly marked deprecated here"
//@ diag: 69:3 warning "'A5' is deprecated"
//@ diag: 69:3 note "in instantiation of template type alias 'A5' requested here"
//@ diag: 49:39 note "'A5' has been explicitly marked deprecated here"
//@ diag: 70:6 warning "'MA1' is deprecated"
//@ diag: 70:6 note "in instantiation of template type alias 'MA1' requested here"
//@ diag: 52:33 note "'MA1' has been explicitly marked deprecated here"
//@ diag: 71:6 warning "'MA2' is deprecated"
//@ diag: 71:6 note "in instantiation of template type alias 'MA2' requested here"
//@ diag: 53:33 note "'MA2' has been explicitly marked deprecated here"
//@ diag: 72:6 warning "'MA3' is deprecated"
//@ diag: 72:6 note "in instantiation of template type alias 'MA3' requested here"
//@ diag: 54:39 note "'MA3' has been explicitly marked deprecated here"
//@ diag: 73:15 warning "'MA' is deprecated"
//@ diag: 73:15 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 60:38 note "'MA' has been explicitly marked deprecated here"
//@ diag: 74:15 warning "'MA2' is deprecated"
//@ diag: 74:15 note "in instantiation of template type alias 'MA2' requested here"
//@ diag: 61:42 note "'MA2' has been explicitly marked deprecated here"

struct [[deprecated]] Old {};
template<class T> using D [[deprecated]] = T;
template<class T> struct [[deprecated]] DC {};

template<class T> using A1 [[deprecated]] = Old;
template<class T> using A2 [[deprecated]] = D<int>;
template<class T> using A3 [[deprecated]] = DC<int>;
template<class T = Old> using A4 [[deprecated]] = T;
template<class T = D<int>> using A5 [[deprecated]] = T;

struct S {
  template<class T> using MA1 [[deprecated]] = Old;
  template<class T> using MA2 [[deprecated]] = D<int>;
  template<class T = Old> using MA3 [[deprecated]] = T;
  using NMA = D<int>;
};

template<class U>
struct Outer {
  template<class T = Old> using MA [[deprecated]] = Old;
  template<class T = D<int>> using MA2 [[deprecated]] = D<int>;
};

void use_aliases() {
  A1<int> a1;
  A2<int> a2;
  A3<int> a3;
  A4<> a4;
  A5<> a5;
  S::MA1<int> ma1;
  S::MA2<int> ma2;
  S::MA3<> ma3;
  Outer<int>::MA<> oma1;
  Outer<int>::MA2<> oma2;
  (void)a1; (void)a2; (void)a3; (void)a4; (void)a5;
  (void)ma1; (void)ma2; (void)ma3; (void)oma1; (void)oma2;
}
