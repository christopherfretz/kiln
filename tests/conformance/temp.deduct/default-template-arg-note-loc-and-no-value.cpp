// [temp.param], [temp.deduct] (WP-4850): a hard error while instantiating a
// function template's default template argument places the "in instantiation of
// default argument for '...'" note at the function template declaration (not
// the call site) and prints undeduced parameters as `(no value)` in the
// "while substituting deduced template arguments into function template '...'"
// note, while the candidate-ignored note shows only the prior deduced/defaulted
// arguments.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:17 error "static assertion failed due to requirement 'sizeof(int) == 0': boom"
//@ diag: 25:36 note "in instantiation of template class 'Boom<int>' requested here"
//@ diag: 26:5 note "in instantiation of default argument for 'sel1<int>' required here"
//@ diag: 27:10 note "while substituting deduced template arguments into function template 'sel1' [with T = int, $1 = (no value)]"
//@ diag: 21:27 note "expression evaluates to '4 == 0'"
//@ diag: 27:10 error "no matching function for call to 'sel1'"
//@ diag: 26:5 note "candidate template ignored: substitution failure [with T = int]"
//@ diag: 31:10 error "no matching function for call to 'sel2'"
//@ diag: 30:5 note "candidate template ignored: substitution failure [with T = int, U = int]: no type named 'type' in 'Boom<int>'"

template<class T> struct Boom {
  static_assert(sizeof(T) == 0, "boom");
  using type = int;
};

template<class T, class = typename Boom<T>::type>
int sel1(int) { return 1; }
int r1 = sel1<int>(0);

template<class T, class U = int, class V = typename Boom<T>::type, class = char, class... Ts>
int sel2(Ts...) { return 1; }
int r2 = sel2<int>(1, 2.0);
