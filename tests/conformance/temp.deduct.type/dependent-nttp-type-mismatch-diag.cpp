// WP-4546: the substitution-failure note names the deduced and substituted types.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 9:14 error "no matching function for call to 'fd'"
//@ diag: 8:46 note "candidate template ignored: substitution failure [with T = int]: deduced non-type template argument does not have the same type as the corresponding template parameter ('int' vs 'decltype(int{} + 0L)' (aka 'long'))"
template<int N> struct W {};
template<class T, decltype(T{} + 0L) N> char fd(W<N>, T);
auto error = fd(W<0>{}, 0);
