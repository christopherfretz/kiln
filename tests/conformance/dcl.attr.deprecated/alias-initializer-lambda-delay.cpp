// [dcl.attr.deprecated]/4, [temp.alias] (WP-4850): deprecation warnings inside
// translation-unit / namespace-scope alias-template substitutions and
// variable-template declaration instantiations inherit the enclosing variable
// initializer's delay point (including across nested lambdas and static inline
// member initializers) and keyword-started block-scope declaration delay
// points, omitting the alias/variable instantiation notes just as Clang does.
// Expression statements, leading type-name block-scope declarations, delayed
// default member initializers, inline member function bodies, member `using`
// alias-declarations, member alias templates, non-lambda local classes inside
// lambda initializers, and variable-template definition instantiations keep
// their instantiation notes.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 102:3 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 107:16 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 108:12 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 109:13 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 123:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 124:21 note "in instantiation of template type alias 'D' requested here"
//@ diag: 125:3 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 117:18 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 122:15 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 133:16 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 134:18 note "in instantiation of template type alias 'D' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 143:19 note "in instantiation of template type alias 'D' requested here"
//@ diag: 144:28 note "in instantiation of variable template specialization 'vt2' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 141:19 note "in instantiation of template type alias 'D' requested here"
//@ diag: 142:19 note "in instantiation of variable template specialization 'vt1<int>' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 89:38 warning "'depf' is deprecated: df"
//@ diag: 143:19 note "in instantiation of template type alias 'D' requested here"
//@ diag: 144:28 note "in instantiation of variable template specialization 'vt2<int>' requested here"
//@ diag: 88:3 note "'depf' has been explicitly marked deprecated here"

[[deprecated("df")]] int depf(int);
template<class T> using D = decltype(depf(T()));

// Namespace-scope lambda parameter, lambda body, and variable initializers:
// all delayed -> no alias note.
auto ns_l = [](D<int>){};
auto ns_m = []{ D<int> x; };
int ns_s = sizeof(D<int>);
int ns_v = D<int>{};
constexpr auto ns_k = sizeof(D<int>);

// Function scope: leading type-name decl & expression statements keep notes;
// keyword-started decl, initializers, and lambdas inside initializers omit them.
void fn_scope() {
  D<int> a;
  const D<int> ca = 0;
  auto fl = [](D<int>){};
  auto fm = []{ D<int> x; };
  int fs = sizeof(D<int>);
  (void)sizeof(D<int>);
  (void)[](D<int>){};
  (void)[]{ D<int> x; };
}

// Class scope: field and static inline initializers omit notes (and deprecated
// static inline member suppresses its initializer); member `using`, member
// alias template, NSDMI, and inline member function body keep notes.
struct C {
  D<int> f1;
  int n = sizeof(D<int>);
  static inline int sn = sizeof(D<int>);
  static inline auto sl = [](D<int>){};
  static inline auto sm = []{ D<int> x; };
  [[deprecated]] static inline int dsn = sizeof(D<int>);
  void mf() { D<int> x; }
  using Mem = D<int>;
  template<class T> using MA = D<T>;
  MA<int> ma;
};

// Non-lambda local class inside a lambda initializer resets delay: field omits
// note, member `using` and member function body keep notes.
auto nested = []{
  struct L {
    D<int> x;
    using LM = D<int>;
    void lmf() { D<int> y; }
  };
};

// Variable template specialization: in a variable initializer, declaration
// instantiation is delayed (no notes) while definition instantiation keeps
// 'D' and 'vt<int>'; in an expression statement both keep their notes.
template<class T> D<T> vt1 = 0;
int use_vt_init = vt1<int>;
template<class T> D<T> vt2 = 0;
void use_vt_expr() { (void)vt2<int>; }
