// [temp.names]/5: `template` is not permitted before a destructor name
// (`~T`, `~S`, `Q::template ~X`, `~decltype(...)`, `~X<int>`). Recovery
// continues through the destructor call with no cascading errors (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 25:38 error "'template' keyword not permitted in destructor name"
//@ diag: 26:20 error "'template' keyword not permitted in destructor name"
//@ diag: 27:33 error "'template' keyword not permitted in destructor name"
//@ diag: 28:37 error "'template' keyword not permitted in destructor name"
//@ diag: 29:53 error "'template' keyword not permitted in destructor name"
//@ diag: 30:60 error "'template' keyword not permitted in destructor name"
//@ diag: 31:38 error "'template' keyword not permitted in destructor name"
//@ diag: 32:20 error "'template' keyword not permitted in destructor name"
//@ diag: 33:39 error "'template' keyword not permitted in destructor name"
//@ diag: 34:42 error "'template' keyword not permitted in destructor name"

namespace old {
template<class> struct X {
  ~X() {}
};
}
struct S : old::X<int> {};

template<class T> void d1(T* p) { p->template ~T(); int a = 1; (void)a; }
void d2(S* s) { s->template ~S(); int b = 2; (void)b; }
void d4(S* s) { s->old::X<int>::template ~X(); int d = 4; (void)d; }
template<class T> void d5(T& r) { r.template ~T(); int e = 5; (void)e; }
template<class T> void d6(T* p) { p->::old::X<int>::template ~X(); int f = 6; (void)f; }
template<class T> void d7(T* p) { p->old::template X<int>::template ~X(); int g = 7; (void)g; }
template<class T> void d8(T* p) { p->template ~decltype(*p)(); int h = 8; (void)h; }
void d9(S* s) { s->template ~decltype(*s)(); int i = 9; (void)i; }
template<class T> void d10(T* p) { p->template ~X<int>(); int j = 10; (void)j; }
template<class T> void d11(T* p) { p->T::template ~T(); int k = 11; (void)k; }

void inst(S* s) {
  d1(s);
  d5(*s);
  d6(s);
  d8(s);
  d11(s);
}
