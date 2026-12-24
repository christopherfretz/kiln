// The place list of a key (spec/ast.md §18.14.12): a `__builtin_invoke` without
// arguments makes its call after the mark that its attempts are taken from, and the
// `*` of its callee comes before it; both keep their places (WP-5938).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -fclang-compat=22
//@ skip(clang): the option is kiln's
//@ written-refs: attempts-of-the-expression-before-builtin-invoke.refs
template <class T> struct E;
template <class T> struct E<T *> { using type = int; };
template <class T> struct Callee {
  template <class U = T, class = typename E<U *>::type> U operator()() const;
};
template <class T> struct Plain { T operator()() const; };
template <class T> struct Deref {
  template <class U = T, class = typename E<U *>::type> Plain<U> &operator*() const;
};
int invoke(Callee<int> f) { return __builtin_invoke(f); }
char invoke_deref(Deref<char> f) { return __builtin_invoke(*f); }
