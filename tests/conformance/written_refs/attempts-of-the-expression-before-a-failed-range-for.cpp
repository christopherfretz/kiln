// attempts-of-the-expression-before-a-trait.cpp for a range-based for statement
// whose head is an error: the attempts of the range expression `*p` belong to its
// operator, not to the loop variable (WP-5938).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ expect: compile-fail
//@ written-refs: attempts-of-the-expression-before-a-failed-range-for.refs
template <class T> struct P;
struct NoEnd { int *begin(); };
template <class T> struct P<T *> { template <class U = T> U &operator*(); };
void failed(P<NoEnd *> p) { for (auto i : *p) (void)i; }
