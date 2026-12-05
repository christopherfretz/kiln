// WP-4632: the two vector forms can give conflicting deductions of T.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 15:3 error "no matching function for call to 'mixed'"
//@ diag: 12:31 note "candidate template ignored: deduced conflicting types for parameter 'T' ('unsigned int' vs. 'int')"

using Gnu4 = char __attribute__((vector_size(4)));
using Ext4 = char __attribute__((ext_vector_type(4)));
template<class T, T N> using Gnu = char __attribute__((vector_size(N)));
template<class T, T N> using Ext = char __attribute__((ext_vector_type(N)));
template<class T, T A, T B> T mixed(Gnu<T,A>, Ext<T,B>);
template<class T, T A, T B> T independent(Gnu<T,A>, T, Ext<T,B>);
void use() {
  mixed(Gnu4{}, Ext4{});
  static_assert(__is_same(decltype(independent(Gnu4{}, 'a', Ext4{})), char));
}
