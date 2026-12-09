// [class.access]/4, [temp.alias] (WP-4861): an alias template directly inside
// `export` or `export { ... }` enters its own `Export` context for access
// checking (matching clang `CheckTemplateIdType`, where `isFileContext()` is
// `TranslationUnit | Namespace` only), so private members of the use site's
// class are inaccessible even inside the class, whereas plain translation-unit
// and `export namespace` aliases inherit the use site's access.
//@ std: c++23
//@ args: -x c++-module
//@ expect: compile-fail
//@ strict-diags
//@ diag: 31:26 error "'Priv' is a private member of 'C'"
//@ diag: 47:3 note "in instantiation of template type alias 'ExpT' requested here"
//@ diag: 42:9 note "implicitly declared private here"
//@ diag: 32:51 error "'priv_fn' is a private member of 'C'"
//@ diag: 48:3 note "in instantiation of template type alias 'ExpE' requested here"
//@ diag: 43:14 note "implicitly declared private here"
//@ diag: 34:21 error "'Priv' is a private member of 'C'"
//@ diag: 49:3 note "in instantiation of template type alias 'ExpBT' requested here"
//@ diag: 42:9 note "implicitly declared private here"
//@ diag: 35:47 error "'priv_fn' is a private member of 'C'"
//@ diag: 50:3 note "in instantiation of template type alias 'ExpBE' requested here"
//@ diag: 43:14 note "implicitly declared private here"
//@ diag: 31:26 error "'Priv' is a private member of 'C'"
//@ diag: 52:5 note "in instantiation of template type alias 'ExpT' requested here"
//@ diag: 42:9 note "implicitly declared private here"
//@ diag: 32:51 error "'priv_fn' is a private member of 'C'"
//@ diag: 53:5 note "in instantiation of template type alias 'ExpE' requested here"
//@ diag: 43:14 note "implicitly declared private here"
export module m;
template<class T> using PlainT = typename T::Priv;
export template<class T> using ExpT = typename T::Priv;
export template<class T> using ExpE = decltype(T::priv_fn());
export {
  template<class T> using ExpBT = typename T::Priv;
  template<class T> using ExpBE = decltype(T::priv_fn());
}
export namespace EN {
  template<class T> using ENT = typename T::Priv;
}

class C {
  using Priv = int;
  static int priv_fn();
public:
  PlainT<C> a1;
  EN::ENT<C> a2;
  ExpT<C> a3;
  ExpE<C> a4;
  ExpBT<C> a5;
  ExpBE<C> a6;
  void f() {
    ExpT<C> x1; (void)x1;
    ExpE<C> x2; (void)x2;
  }
};
