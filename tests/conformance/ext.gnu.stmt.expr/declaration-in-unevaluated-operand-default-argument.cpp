// [temp.inst]/4, /5: a default argument of a member function of a local class,
// in a statement expression in an unevaluated operand, is evaluated where the
// call uses it, also as it is substituted with the enclosing template
// (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-gnu-statement-expression
//@ diag: 10:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 12:46 note "in instantiation of function template specialization 'c<int, 1>' requested here"
template<class T, int N> constexpr int c() { return T::none; }
template<class T> void default_argument() {
    (void)sizeof(({ struct Z { int h(int x = c<T, 1>()) { return x; } }; Z().h(); }));
}
template void default_argument<int>();
