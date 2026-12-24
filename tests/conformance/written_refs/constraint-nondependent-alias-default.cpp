// A default template argument that names an alias template constrained by a
// variable specialization: the account of the default's key failed kiln's own
// check ("unaccounted mismatch"), WP-5599.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-nondependent-alias-default.refs
template <class T> constexpr bool w = sizeof(T) == 4;
template <class T> requires w<int> using B = T;
template <class T, class U = B<T>> struct D { D() {} };
template <class T> struct Z { D<T> d; };
Z<char> z;
