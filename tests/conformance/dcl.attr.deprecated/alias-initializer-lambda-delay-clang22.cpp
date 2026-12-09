// [dcl.attr.deprecated]/4, [temp.alias] (WP-4850): Clang 22 diagnoses
// `[[deprecated]]` on `typename T::X` during alias substitution; the same
// variable-initializer, lambda, static-member, class-scope, and
// variable-template delay rules apply as for `decltype(...)` aliases.
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 70:3 note "in instantiation of template type alias 'D' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 75:16 note "in instantiation of template type alias 'D' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 86:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 87:21 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 80:18 note "in instantiation of template type alias 'D' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 85:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 61:19 warning "'X' is deprecated: sx"
//@ diag: 91:19 note "in instantiation of template type alias 'D' requested here"
//@ diag: 92:19 note "in instantiation of variable template specialization 'vt<S>' requested here"
//@ diag: 60:22 note "'X' has been explicitly marked deprecated here"

struct S { using X [[deprecated("sx")]] = int; };
template<class T> using D = typename T::X;

auto ns_l = [](D<S>){};
auto ns_m = []{ D<S> x; };
int ns_s = sizeof(D<S>);
int ns_v = D<S>{};
constexpr auto ns_k = sizeof(D<S>);

void fn_scope() {
  D<S> a;
  const D<S> ca = 0;
  auto fl = [](D<S>){};
  auto fm = []{ D<S> x; };
  int fs = sizeof(D<S>);
  (void)sizeof(D<S>);
}

struct C {
  D<S> f1;
  int n = sizeof(D<S>);
  static inline int sn = sizeof(D<S>);
  static inline auto sl = [](D<S>){};
  static inline auto sm = []{ D<S> x; };
  [[deprecated]] static inline int dsn = sizeof(D<S>);
  void mf() { D<S> x; }
  using Mem = D<S>;
  template<class T> using MA = D<T>;
  MA<S> ma;
};

template<class T> D<T> vt = 0;
int use_vt_init = vt<S>;
