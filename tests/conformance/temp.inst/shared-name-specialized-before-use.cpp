// [temp.expl.spec]/7 requires no diagnostic. As on main since WP-5674,
// the template definition alone does not instantiate V<char>::n.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ xfail(kiln): WP-6831, the specialization precedes the use that needs the definition
//@ skip(gcc): g++ accepts the specialization
//@ diag: 13:32 error "explicit specialization of 'n' after instantiation"
//@ diag: 11:58 note "implicit instantiation first required here"
template <class T> struct V { static const int n; };
template <class T> int read_declared() { return V<char>::n; }
template <class T> const int V<T>::n = 5;
template <> const int V<char>::n = 7;
template int read_declared<long>();
