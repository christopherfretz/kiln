// attempts-of-the-expression-before-a-failed-range-for.cpp at -fclang-compat=19
// (WP-5938); the error has to stand in the test itself.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -fclang-compat=19
//@ skip(clang): the option is kiln's
//@ expect: compile-fail
//@ written-refs: attempts-of-the-expression-before-a-failed-range-for-cxx19.refs
template <class T> struct P;
struct NoEnd { int *begin(); };
template <class T> struct P<T *> { template <class U = T> U &operator*(); };
void failed(P<NoEnd *> p) { for (auto i : *p) (void)i; }
