// WP-4577: [temp.param]/12 rejects the defaults on the friend itself.
// Clang instead diagnoses the duplicate default during instantiation.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): Clang diagnoses redefinition of the default on instantiation
//@ diag: 11:41 error "default template argument not permitted on a friend template"
//@ diag: 18:41 error "default template argument not permitted on a friend template"

namespace DefaultRedef {
template<class V> struct S { template<V v = V{}> friend struct Y; };
template<int v = 0> struct Y {};
S<int> s;
}

namespace QualDefaultRedef {
template<int v = 0> struct Y;
template<class V> struct S { template<V v = V{}> friend struct QualDefaultRedef::Y; };
S<int> s;
}
