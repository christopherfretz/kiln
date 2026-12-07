// [temp.dep.expr]/3, [temp.res.general]/6: when both the class and the
// canonical conversion target type are non-dependent (`operator void_t<T>*`
// -> `operator void*`), lookup runs at template definition and diagnoses a
// missing conversion function immediately, matching clang 19 and 22 (WP-4704).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 11:35 error "no member named 'operator void *' in 'S'"
//@ diag: 12:40 error "no member named 'operator void *' in 'S'"
template<class...> using void_t = void;
struct S { operator int() const; };
template<class T> void f(S s) { s.operator void_t<T>*(); }
template<class T> void g() { (void)&S::operator void_t<T>*; }
