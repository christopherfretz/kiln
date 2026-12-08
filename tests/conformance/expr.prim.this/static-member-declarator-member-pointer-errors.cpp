// [expr.unary.op]/3-4, [expr.prim.this]/3: rejected side of
// static-member-declarator-member-pointer.cpp. Only an unparenthesized `&C::m`
// without a postfix suffix forms a pointer to member without `this`:
// parenthesized `&(C::m)`, unqualified `&m`, non-`&` `C::m`, postfix
// `&C::arr[0]` / `&C::mf()`, and non-`&` member uses nested inside a template
// argument of `&C::template nt<...>` still use `this` implicitly and are
// rejected in a static member function declaration, default argument, or body.
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 35:42 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 37:43 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 38:39 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 39:39 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 40:40 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 36:57 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 41:54 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 42:35 error "invalid use of non-static data member 'own'"
//@ diag: 43:39 error "invalid use of non-static data member 'own'"
//@ diag: 45:19 error "invalid use of member 'own' in static member function"
//@ diag: 53:58 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 54:56 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 55:53 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 56:80 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 53:58 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 59:9 note "in instantiation of template class 'CT<int>' requested here"
//@ diag: 54:56 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 55:53 error "'this' cannot be implicitly used in a static member function declaration"
//@ diag: 56:80 error "'this' cannot be implicitly used in a static member function declaration"

struct S {
  int own;
  int arr[2];
  int& mf();
  static auto f_paren() -> decltype(&(S::own));
  static void f_noexcept_paren() noexcept(noexcept(&(S::own)));
  static auto f_unqual_amp() -> decltype(&own);
  static auto f_qual() -> decltype(S::own);
  static auto f_sub() -> decltype(&S::arr[0]);
  static auto f_call() -> decltype(&S::mf());
  static void f_noexcept_sizeof() noexcept(sizeof(S::own) > 0);
  static void f_def_qual(int = S::own);
  static void f_def_paren(int* = &(S::own));
  static void f_body_paren() {
    auto p = &(S::own);
    (void)p;
  }
};

template <class T> struct CT {
  int own;
  template <unsigned long N> void nt();
  template <class U> static auto f1(U) -> decltype(&(CT::own), U());
  template <class U> static auto f2(U) -> decltype(CT::own, U());
  template <class U> static auto f3(U) -> decltype(&own, U());
  template <class U> static auto f4(U) -> decltype(&CT::template nt<sizeof(CT::own)>, U());
};

CT<int> ct;
