// A function template declared at namespace scope and declared or
// defined as a friend of a class that is not templated (spec/ast.md
// §18.9.1, WP-3919): each declaration's types get their own rows, keyed
// by the function template specialization.
//@ written-refs: spec-redecl-friend.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct A { struct Y {}; };
template <class T> typename T::Y k(T);
struct X { template <class T> friend typename T::Y k(T) { return {}; } };
template <class T> typename T::Y k2(T);
struct X2 { template <class T> friend typename T::Y k2(T); };
template <class T> typename T::Y k2(T) { return {}; }
void use() {
  k(A{});
  k2(A{});
}
