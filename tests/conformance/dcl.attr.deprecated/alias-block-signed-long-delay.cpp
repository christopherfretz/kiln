// [dcl.attr.deprecated]/4, [temp.alias] (WP-4850): block-scope and `for`-init
// declarations starting with `signed`, `unsigned`, `short`, or `long` delay
// alias-substitution deprecation warnings (omitting the alias note) only when
// the next token is not `(`, matching Clang's tentative-declarator rule.
// Declarations starting with `const`, `static`, `typedef`, `constexpr`, or
// `extern` delay unconditionally even when followed by a parenthesized
// declarator.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 79:14 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 80:18 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 81:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 82:16 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 83:13 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 84:19 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 112:14 note "in instantiation of template type alias 'D' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 114:14 note "in instantiation of template type alias 'D' requested here"
//@ diag: 119:18 note "in instantiation of function template specialization 'tf<int>' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 115:18 note "in instantiation of template type alias 'D' requested here"
//@ diag: 119:18 note "in instantiation of function template specialization 'tf<int>' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 116:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 119:18 note "in instantiation of function template specialization 'tf<int>' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:38 warning "'depf' is deprecated: df"
//@ diag: 117:16 note "in instantiation of template type alias 'D' requested here"
//@ diag: 119:18 note "in instantiation of function template specialization 'tf<int>' requested here"
//@ diag: 74:3 note "'depf' has been explicitly marked deprecated here"

[[deprecated("df")]] int depf(int);
template<class T> using D = decltype(depf(T()));

// Next token is `(`: tentative declarator -> alias note kept.
void fn_lparen() {
  long (*p1)(D<int>);
  unsigned (*p2)(D<int>);
  short (*p3)(D<int>);
  signed (*p4)(D<int>);
  long (q3)(D<int>);
  for (long (*q5)(D<int>) = nullptr;;) break;
}

// Next token is not `(`: unambiguously a declaration -> alias note omitted.
void fn_non_lparen() {
  long long (*p1)(D<int>);
  unsigned long (*p2)(D<int>);
  long x[sizeof(D<int>)];
  unsigned y[sizeof(D<int>)];
  short z[sizeof(D<int>)];
  signed w[sizeof(D<int>)];
  for (long i[sizeof(D<int>)];;) break;
}

// Non-type leading specifiers followed by a parenthesized declarator -> alias
// note omitted.
void fn_other_kw() {
  const int (*c1)(D<int>);
  static int (*s1)(D<int>);
  typedef int (*t1)(D<int>);
  constexpr int (*ce1)(D<int>) = nullptr;
  extern int (*ex1)(D<int>);
}

// Inside a function template body: non-dependent `long (*)(D<int>)` keeps the
// alias note at parse time while `long long (*)(D<int>)` omits it; dependent
// `D<T>` keeps both alias and function-template instantiation notes.
template<class T> void tf() {
  long (*p1)(D<int>);
  long long (*p2)(D<int>);
  long (*p3)(D<T>);
  unsigned (*p4)(D<T>);
  short (*p5)(D<T>);
  signed (*p6)(D<T>);
}
void inst_tf() { tf<int>(); }
