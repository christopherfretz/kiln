// [temp.inst]/4, [temp.expl.spec]/2 (C++20, CWG 727, WP-4175):
// Once an uninitialized dependent-type in-class explicit specialization of an
// `inline` / `constexpr` member variable template is used, its deferred
// default-initialization is instantiated and ill-formed types are diagnosed.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 38:15 warning "explicit specialization cannot have a storage class"
//@ diag: 43:27 error "constexpr variable 'k<int>' must be initialized by a constant expression"
//@ diag: 60:19 note "in instantiation of static data member 'C<int>::k<int>' requested here"
//@ diag: 48:24 error "default initialization of an object of const type 'const int'"
//@ diag: 61:29 note "in instantiation of static data member 'R<const int>::r<int>' requested here"
//@ diag: 48:24 error "declaration of reference variable 'r<int>' requires an initializer"
//@ diag: 62:22 note "in instantiation of static data member 'R<int &>::r<int>' requested here"
//@ diag: 37:24 error "no matching constructor for initialization of 'ND'"
//@ diag: 58:22 note "in instantiation of static data member 'T<ND>::u<int>' requested here"
//@ diag: 32:3 note "candidate constructor not viable: requires 1 argument, but 0 were provided"
//@ diag: 31:8 note "candidate constructor (the implicit copy constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 31:8 note "candidate constructor (the implicit move constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 38:31 error "no matching constructor for initialization of 'ND'"
//@ diag: 59:29 note "in instantiation of static data member 'T<ND>::u<long>' requested here"
//@ diag: 32:3 note "candidate constructor not viable: requires 1 argument, but 0 were provided"
//@ diag: 31:8 note "candidate constructor (the implicit copy constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 31:8 note "candidate constructor (the implicit move constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 54:26 error "no matching constructor for initialization of 'ND'"
//@ diag: 63:36 note "in instantiation of static data member 'Outer<ND>::Inner::u<int>' requested here"
//@ diag: 32:3 note "candidate constructor not viable: requires 1 argument, but 0 were provided"
//@ diag: 31:8 note "candidate constructor (the implicit copy constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 31:8 note "candidate constructor (the implicit move constructor) not viable: requires 1 argument, but 0 were provided"

struct ND {
  ND(int);
};

template <class U> struct T {
  template <class X> static inline U u{1};
  template <> inline U u<int>;
  template <> static inline U u<long>;
};

template <class U> struct C {
  template <class X> static constexpr U k = 1;
  template <> constexpr U k<int>;
};

template <class U> struct R {
  template <class X> static inline U r = 1;
  template <> inline U r<int>;
};

template <class U> struct Outer {
  struct Inner {
    template <class X> static inline U u{1};
    template <> inline U u<int>;
  };
};

auto* p_nd = &T<ND>::u<int>;
auto* p_nd_static = &T<ND>::u<long>;
int x_k = C<int>::k<int>;
int x_const = R<const int>::r<int>;
int x_ref = R<int&>::r<int>;
auto* p_inner = &Outer<ND>::Inner::u<int>;
