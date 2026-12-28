// GNU / clang class attributes that change the emitted code, on the first
// declaration only: `trivial_abi`, `may_alias` and the rest hold for the
// specializations of a class template and for a member class; an explicit
// specialization's `trivial_abi`, `visibility` and `internal_linkage` count on its
// definition only. spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu -O1 -Wno-ignored-attributes
template <class T> struct __attribute__((trivial_abi)) R;
template <class T> struct R { T i; ~R(); };
void take(R<int>);
void give(R<int> *p) { take(*p); }
template <class T> struct O { struct __attribute__((trivial_abi)) M; };
template <class T> struct O<T>::M { T i; ~M(); };
void take(O<int>::M);
void give(O<int>::M *p) { take(*p); }
template <> struct __attribute__((trivial_abi)) R<long>;
template <> struct R<long> { long i; ~R(); };
void take(R<long>);
void give(R<long> *p) { take(*p); }

template <class T> struct __attribute__((may_alias)) A;
template <class T> struct A { T i; };
int alias(A<int> *a, float *f) { a->i = 1; *f = 2; return a->i; }
template <> struct __attribute__((may_alias)) A<long>;
template <> struct A<long> { long i; };
long alias(A<long> *a, float *f) { a->i = 1; *f = 2; return a->i; }

template <class T> struct V;
template <> struct __attribute__((visibility("hidden"))) V<int>;
template <> struct V<int> { void f(); virtual void g(); };
void V<int>::f() {}
void V<int>::g() {}
template <> struct V<char>;
template <> struct __attribute__((visibility("hidden"))) V<char> { void f(); virtual void g(); };
void V<char>::f() {}
void V<char>::g() {}
template <> struct __attribute__((internal_linkage)) V<long>;
template <> struct V<long> { void f(); };
void V<long>::f() {}
