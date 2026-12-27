// GNU `may_alias` on a friend declaration: kept by a member template defined
// in its class, not given by a friend template of a templated class (clang
// and g++). spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu -O2
struct Outer {
  template <class T> struct S;
  template <class T> friend struct __attribute__((may_alias)) S;
  template <class T> struct S { T i; };
};
template <class U> struct OuterTemplate {
  template <class T> struct S;
  template <class T> friend struct __attribute__((may_alias)) S;
  template <class T> struct S { T i; };
};
int kept(Outer::S<int> *a, float *b) { a->i = 1; *b = 2; return a->i; }
int dropped(OuterTemplate<int>::S<int> *a, float *b) { a->i = 1; *b = 2; return a->i; }
