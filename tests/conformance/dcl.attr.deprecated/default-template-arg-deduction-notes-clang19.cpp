// [dcl.attr.deprecated]/4, [temp.alias], [temp.param] (WP-4850): at Clang 19,
// deprecation warnings held back during function template deduction emit
// without SFINAE instantiation stack notes, while class template default
// template arguments emit both the alias and default-argument notes at the
// template-id use site.
//@ requires: clang<22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 19:38 warning "'depf' is deprecated: df"
//@ diag: 18:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 19:38 warning "'depf' is deprecated: df"
//@ diag: 18:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 19:38 warning "'depf' is deprecated: df"
//@ diag: 27:27 note "in instantiation of template type alias 'D' requested here"
//@ diag: 28:1 note "in instantiation of default argument for 'Box<int>' required here"
//@ diag: 18:3 note "'depf' has been explicitly marked deprecated here"

[[deprecated("df")]] int depf(int);
template<class T> using D = decltype(depf(T()));

template<class T, class = D<T>> int sel1(int) { return 1; }
int r1 = sel1<int>(0);

template<class T, class U = D<T>> int sel2(T) { return 1; }
int r2 = sel2(0);

template<class T, class = D<T>> struct Box {};
Box<int> b;
