// WP-4632: before C++17 a vector bound alone cannot deduce the NTTP type.
//@ expect: compile-fail
//@ std: c++14
//@ strict-diags
//@ diag: 19:3 error "no matching function for call to 'gnu'"
//@ diag: 14:26 note "candidate template ignored: couldn't infer template argument 'T'"
//@ diag: 20:3 error "no matching function for call to 'ext'"
//@ diag: 15:26 note "candidate template ignored: couldn't infer template argument 'T'"

using Gnu4 = char __attribute__((vector_size(4)));
using Ext4 = char __attribute__((ext_vector_type(4)));
template<class T, T N> using Gnu = char __attribute__((vector_size(N)));
template<class T, T N> using Ext = char __attribute__((ext_vector_type(N)));
template<class T, T N> T gnu(Gnu<T,N>);
template<class T, T N> T ext(Ext<T,N>);
template<class T, T N> T independent(Gnu<T,N>, T);

void use() {
  gnu(Gnu4{});
  ext(Ext4{});
  static_assert(__is_same(decltype(independent(Gnu4{}, 'a')), char), "");
}
