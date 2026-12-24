// \`typename M<O>::G\` is a placeholder in a variable template that is a
// member of a class template only (clang rejects the other): a rejected
// variable template of a namespace has no row for \`G\` that names the
// specialization (WP-5676).
//@ std: c++20
//@ expect: compile-fail
//@ written-refs: member-guide-namespace-variable-template.refs
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <class O> struct M {
  template <class T> struct G { G(T, O) {} };
};
template <class O, class T> typename M<O>::G v{T{}, O{}};
auto &r = v<Y, int>;
