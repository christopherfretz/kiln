// [temp.variadic]/8: a pack named in the qualifier or the template arguments
// of a dependent name and not expanded; the diagnostic names it.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 10:49 error "expression contains unexpanded parameter pack 'Ts'"
//@ diag: 11:33 error "requires clause contains unexpanded parameter pack 'Ts'"
//@ diag: 12:58 error "expression contains unexpanded parameter pack 'Us'"
//@ diag: 13:57 error "static assertion contains unexpanded parameter pack 'Ts'"
//@ diag: 14:49 error "initializer contains unexpanded parameter pack 'Ts'"
template <class... Ts> bool variable() { return Ts::v; }
template <class... Ts> requires (Ts::v) void clause();
template <class T, class... Us> bool argument() { return T::template x<Us>; }
template <class... Ts> void assertion() { static_assert(Ts::v); }
template <class... Ts> void lambda() { auto l = [] { return Ts::v; }; }
