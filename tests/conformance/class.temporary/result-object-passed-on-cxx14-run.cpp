// [class.temporary]/4, [class.copy.elision]/1: before C++17 `Y{Y{}}` may
// make a copy; how many are made is the compiler's choice, but each object
// is destroyed once, where it lives (WP-5995).
//@ expect: run
//@ std: c++14
//@ stdout: Y{Y{}} 1
//@ stdout: Y{Y{Y{}}} 1
//@ stdout: base 1
//@ stdout: array 1
//@ stdout: v({Y{}}) 1
//@ stdout: v({(Y{})}) 1
//@ stdout: v({mk()}) 1
//@ stdout: v(Y{Y{}}) 1
//@ stdout: parens 1
//@ stdout: comma 1
//@ stdout: comma temporary 1
//@ stdout: cast 1
//@ stdout: functional cast 1
//@ stdout: static_cast 1
//@ stdout: lvalue cast 1
//@ stdout: const alias 1
//@ stdout: variable 1
//@ stdout: reference 1
//@ stdout: member 1
//@ stdout: member initializer 1
//@ stdout: elements 1
//@ stdout: new 1
//@ stdout: default argument 1
//@ stdout: return 1
//@ stdout: lambda 1
//@ stdout: discarded 1
//@ stdout: loop 1
//@ stdout: template 1
//@ stdout: generic 1
extern "C" int printf(const char*, ...);
int made, gone, wrong, n;
void* live[64];
void born(void* p) { ++made; live[n++] = p; }
void dead(void* p) {
  ++gone;
  for (int i = 0; i < n; ++i) if (live[i] == p) { live[i] = live[--n]; return; }
  ++wrong;
}
struct M {
  int v;
  M(int v = 0) : v(v) { born(this); }
  M(const M& o) : v(o.v) { born(this); }
  ~M() { dead(this); }
};
struct Y { M a; };
struct B : M { int k = 1; };
struct R { M a[2]; };
struct W { Y y; int k; };
struct D { Y y = Y{Y{}}; Y z[2] = {Y{Y{}}, Y{(Y{})}}; };
Y mk() { return Y{}; }
bool f(const Y&) { return true; }
void fb(const B&) {}
void v(Y) {}
void d(const Y& = Y{Y{}}) {}
void dv(Y = Y{(mk())}) {}
Y ret(int k) {
  if (k == 1) return Y{Y{}};
  if (k == 2) return {Y{}};
  Y y;
  return Y{Y{y}};
}
template <class X> void tt() {
  const X& r = X{X{}};
  X x = X{(X{})};
  (void)X{true ? X{} : X{X{}}};
}
template <class X> X tg(X x) { return X{X{x}}; }
// Each entry prints whether every object made was destroyed once.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d\n", name, made > 0 && made == gone && !wrong && !n);
int main() {
  T("Y{Y{}}", f(Y{Y{}}))
  T("Y{Y{Y{}}}", f(Y{Y{Y{}}}))
  T("base", fb(B{B{}}))
  T("array", (void)R{R{}})
  T("v({Y{}})", v({Y{}}))
  T("v({(Y{})})", v({(Y{})}))
  T("v({mk()})", v({mk()}))
  T("v(Y{Y{}})", v(Y{Y{}}))
  T("parens", f(Y{(mk())}))
  T("comma", f(Y{(0, mk())}))
  T("comma temporary", Y y{(Y{Y{}}, Y{})})
  T("cast", f(Y{(Y)Y{}}))
  T("functional cast", f(Y{Y(Y{})}))
  T("static_cast", Y y; f(Y{static_cast<Y>(y)}))
  T("lvalue cast", Y y; f(Y{Y(y)}); v({Y(y)}))
  T("const alias", using A = const Y; f(A{Y{}}); f(Y{A{}}); v({A{}}))
  T("variable", Y y = Y{Y{}}; Y z{Y{Y{}}}; auto a = Y{(Y{})})
  T("reference", const Y& r = Y{Y{}}; Y&& q = Y{(mk())}; const M& m = Y{Y{}}.a)
  T("member", W w{Y{Y{}}, 1}; (void)W{Y{(Y{})}, 2})
  T("member initializer", D d; D e{}; D g{Y{Y{}}})
  T("elements", Y a[3] = {Y{Y{}}, {Y{}}, Y{(mk())}})
  T("new", Y* p = new Y{Y{Y{}}}; delete p; p = new Y(Y{Y{}}); delete p; p = new Y[2]{Y{Y{}}, {}}; delete[] p)
  T("default argument", d(); d(); dv())
  T("return", Y y = ret(1); Y z = ret(2); f(ret(3)))
  T("lambda", auto l = [x = Y{Y{}}]() -> Y { return Y{Y{x}}; }; f(l()))
  T("discarded", Y{Y{}}; (void)Y{(mk())})
  T("loop", for (int i = 0; i < 2 && f(Y{Y{}}); ++i) { Y y = Y{Y{}}; if (i) break; })
  T("template", tt<Y>(); tt<B>())
  T("generic", tg(Y{Y{}}))
}
