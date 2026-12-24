// [temp.expl.spec]/7: an explicit specialization declared after a use that
// would cause an implicit instantiation is ill-formed, also when the use is in
// a non-dependent expression that an instantiation shares with its template
// (WP-5584).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:31 error "explicit specialization of 'n' after instantiation"
//@ diag: 15:48 note "implicit instantiation first required here"
//@ diag: 20:32 error "explicit specialization of 'n' after instantiation"
//@ diag: 16:58 note "implicit instantiation first required here"
//@ diag: 26:23 error "explicit specialization of 'tv' after instantiation"
//@ diag: 23:44 note "implicit instantiation first required here"
template <class T> struct V { static const int n; };
template <class T> int read() { return V<int>::n; }
template <class T> int read_declared() { return V<char>::n; }
template <class T> const int V<T>::n = 5;
template int read<long>();
template <> const int V<int>::n = 7;
template <> const int V<char>::n = 7;
template int read_declared<long>();
template <class T> extern const int tv;
template <class T> int read_var() { return tv<int>; }
template <class T> const int tv = 5;
template int read_var<long>();
template <> const int tv<int> = 7;
