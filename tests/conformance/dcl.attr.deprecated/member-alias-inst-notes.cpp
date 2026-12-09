// [dcl.attr.deprecated]/4, [temp.alias], [temp.res.dep] (WP-4849):
// member alias-declarations and member alias templates do not inherit a class
// deprecation delay point, so alias template instantiation notes are preserved
// for both deprecated expression aliases (`D<int>`) and dependent template-id
// aliases (`Aat<S>`, `Ac<S>`), whereas non-member file-scope alias template
// uses in member fields delay and omit the alias instantiation note (clang<22).
//@ expect: compile-ok
//@ requires: clang<22
//@ strict-diags
//@ diag: 42:38 warning "'g<int>' is deprecated: g"
//@ diag: 53:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 41:21 note "'g<int>' has been explicitly marked deprecated here"
//@ diag: 42:38 warning "'g<int>' is deprecated: g"
//@ diag: 59:17 note "in instantiation of template type alias 'D' requested here"
//@ diag: 41:21 note "'g<int>' has been explicitly marked deprecated here"
//@ diag: 42:38 warning "'g<int>' is deprecated: g"
//@ diag: 65:21 note "in instantiation of template type alias 'D' requested here"
//@ diag: 66:3 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 41:21 note "'g<int>' has been explicitly marked deprecated here"
//@ diag: 48:19 warning "'AT' is deprecated: at"
//@ diag: 48:19 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 71:16 note "in instantiation of template type alias 'Aat' requested here"
//@ diag: 45:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 49:19 warning "'C<int>' is deprecated: c"
//@ diag: 77:16 note "in instantiation of template type alias 'Ac' requested here"
//@ diag: 46:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 49:19 warning "'C<int>' is deprecated: c"
//@ diag: 46:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 84:21 warning "'AT' is deprecated: at"
//@ diag: 84:21 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 85:3 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 45:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 92:3 warning "'MA' is deprecated: ma"
//@ diag: 91:32 note "'MA' has been explicitly marked deprecated here"
//@ diag: 99:6 warning "'AT' is deprecated: at"
//@ diag: 45:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 100:16 warning "'AT' is deprecated: at"
//@ diag: 100:16 note "in instantiation of template type alias 'AT' requested here"
//@ diag: 45:32 note "'AT' has been explicitly marked deprecated here"

template<class T> [[deprecated("g")]] int g(T);
template<class T> using D = decltype(g(T{}));

struct S {
  template<class U> using AT [[deprecated("at")]] = U;
  template<class U> struct [[deprecated("c")]] C {};
};
template<class T> using Aat = typename T::template AT<int>;
template<class T> using Ac = typename T::template C<int>;

// (a) Class-member alias-declaration using file-scope alias template.
struct Ma {
  using Mem = D<int>;
};

// (b) Nested class-member alias-declaration using file-scope alias template.
struct Ob {
  struct I {
    using Mem = D<int>;
  };
};

// (c) Member alias template forwarding to file-scope alias template.
struct Mc {
  template<class T> using MA = D<T>;
  MA<int> x;
};

// (d) Class-member alias-declaration using dependent member alias template.
struct Md {
  using Mem2 = Aat<S>;
};

// Member class template through alias template: member `using` keeps the
// instantiation note; member field delays and omits it.
struct Me {
  using Mem3 = Ac<S>;
  Ac<S> f;
};

// Member alias template referencing a dependent deprecated member alias
// template keeps both alias instantiation notes on a member field.
struct Mf {
  template<class T> using MA = typename T::template AT<int>;
  MA<S> x;
};

// Deprecated member alias template directly on a member field delays (and is
// suppressed when the field itself is [[deprecated]]).
struct Mg {
  template<class U> using MA [[deprecated("ma")]] = U;
  MA<int> x;
  [[deprecated]] MA<int> dx;
};

// Direct member alias template-id in a class: field delays and respects
// [[deprecated]] on the declarator; member `using` emits immediately.
struct Mh {
  S::AT<int> f;
  using U = S::AT<int>;
  [[deprecated]] S::AT<int> df;
};
