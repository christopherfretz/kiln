// [temp.param]/4, [temp.arg.nontype]: the error for a type argument of a
// type-constraint stands at the argument, and not at the concept's name,
// in a template-head, for a parameter of placeholder type and in a
// return-type-requirement (WP-6030). clang 19 and 22 agree.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 17:13 error "template argument for non-type template parameter must be an expression"
//@ diag: 16:24 note "template parameter is declared here"
//@ diag: 18:19 error "template argument for non-type template parameter must be an expression"
//@ diag: 16:24 note "template parameter is declared here"
//@ diag: 19:13 error "template argument for non-type template parameter must be an expression"
//@ diag: 16:24 note "template parameter is declared here"
//@ diag: 21:14 error "template argument for non-type template parameter must be an expression"
//@ diag: 16:24 note "template parameter is declared here"
template <class T, int N> concept S = sizeof(T) >= N;
template <S<int> T> int head(T);
int abbreviated(S<int> auto);
template <S<int> auto V> int value();
template <class T> concept Compound = requires(T t) {
  { t } -> S<int>;
};
