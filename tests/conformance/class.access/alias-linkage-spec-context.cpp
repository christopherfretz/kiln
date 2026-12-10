// [class.access]/4, [temp.alias] (WP-4861): an alias template directly inside
// `extern "C++" { ... }` enters its own `LinkageSpec` context for access
// checking (matching clang `CheckTemplateIdType`, where `isFileContext()` is
// `TranslationUnit | Namespace` only), so private members of the use site's
// class are inaccessible even inside the class or its friends, whereas plain
// translation-unit and nested-namespace aliases inherit the use site's access.
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:21 error "'Priv' is a private member of 'C'"
//@ diag: 45:3 note "in instantiation of template type alias 'LinkT' requested here"
//@ diag: 40:9 note "implicitly declared private here"
//@ diag: 33:47 error "'priv_fn' is a private member of 'C'"
//@ diag: 46:3 note "in instantiation of template type alias 'LinkE' requested here"
//@ diag: 41:14 note "implicitly declared private here"
//@ diag: 32:21 error "'Priv' is a private member of 'C'"
//@ diag: 50:5 note "in instantiation of template type alias 'LinkT' requested here"
//@ diag: 40:9 note "implicitly declared private here"
//@ diag: 33:47 error "'priv_fn' is a private member of 'C'"
//@ diag: 51:5 note "in instantiation of template type alias 'LinkE' requested here"
//@ diag: 41:14 note "implicitly declared private here"
//@ diag: 32:21 error "'Priv' is a private member of 'C'"
//@ diag: 58:3 note "in instantiation of template type alias 'LinkT' requested here"
//@ diag: 40:9 note "implicitly declared private here"
//@ diag: 33:47 error "'priv_fn' is a private member of 'C'"
//@ diag: 59:3 note "in instantiation of template type alias 'LinkE' requested here"
//@ diag: 41:14 note "implicitly declared private here"
template<class T> using PlainT = typename T::Priv;
template<class T> using PlainE = decltype(T::priv_fn());

extern "C++" {
  template<class T> using LinkT = typename T::Priv;
  template<class T> using LinkE = decltype(T::priv_fn());
  namespace LN {
    template<class T> using LNT = typename T::Priv;
  }
}

class C {
  using Priv = int;
  static int priv_fn();
public:
  PlainT<C> a1;
  PlainE<C> a2;
  LinkT<C> a3;
  LinkE<C> a4;
  LN::LNT<C> a5;
  void f() {
    PlainT<C> x1; (void)x1;
    LinkT<C> x2; (void)x2;
    LinkE<C> x3; (void)x3;
  }
  friend void fr();
};

void fr() {
  PlainT<C> x1; (void)x1;
  LinkT<C> x2; (void)x2;
  LinkE<C> x3; (void)x3;
}
