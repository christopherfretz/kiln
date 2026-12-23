// [over.match.viable]/3, [temp.constr.atomic]/3: the requires-clause of a
// lambda called in the constraints of a function is not satisfied in an
// explicit specialization and instantiation, or is ill-formed itself.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 18:18 error "no function template matches function template specialization 'f'"
//@ diag: 21:15 error "explicit instantiation of 'g' does not refer to a function template"
//@ diag: 24:67 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 25:12 error "no matching function for call to 'not_bool'"
//@ diag: 28:71 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 29:12 error "no matching function for call to 'not_constant'"
//@ diag: 31:64 error "no member named 'nope' in 'S'"
//@ diag: 33:12 error "no matching function for call to 'inner'"
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class T> void f(T *) requires ([](T *) requires (T::v) { return true; }((T *)nullptr));
template <> void f(S *);
template <> void f(N *);
template <class T> void g(T *) requires ([](T *) requires (T::v) { return true; }((T *)nullptr)) {}
template void g(S *);
template void g(N *);

template <class T> constexpr int number() { return T::v; }
template <class T> void not_bool(T *) requires ([](T *) requires (number<T>()) { return true; }((T *)nullptr));
void a() { not_bool((S *)nullptr); }

template <class T> bool run_time();
template <class T> void not_constant(T *) requires ([](T *) requires (run_time<T>()) { return true; }((T *)nullptr));
void b() { not_constant((S *)nullptr); }

template <class T> struct Inner { static constexpr bool v = T::nope; };
template <class T> void inner(T *) requires ([](T *) requires (Inner<T>::v) { return true; }((T *)nullptr));
void c() { inner((S *)nullptr); }
