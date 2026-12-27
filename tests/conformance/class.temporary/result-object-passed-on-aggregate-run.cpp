// [class.temporary]/4, [dcl.init.list]/3.2, [dcl.init.general]/16.6.1: from
// C++17 on `Y{Y{}}` is the inner prvalue itself. One object is made and it
// is destroyed once, in every place an aggregate can be written that way and
// for every operand that passes its result object on: parentheses, the right
// operand of a comma, a cast to the same class. kiln bound the object once
// for each pair of braces and destroyed it twice (WP-5995).
//@ expect: run
//@ std: c++17
//@ stdout: Y{Y{}} 1/1/0
//@ stdout: Y{Y{Y{}}} 1/1/0
//@ stdout: base 1/1/0
//@ stdout: array 2/2/0
//@ stdout: v({Y{}}) 1/1/0
//@ stdout: v({(Y{})}) 1/1/0
//@ stdout: v({mk()}) 1/1/0
//@ stdout: v(Y{Y{}}) 1/1/0
//@ stdout: parens 1/1/0
//@ stdout: comma 1/1/0
//@ stdout: comma temporary 2/2/0
//@ stdout: cast 1/1/0
//@ stdout: functional cast 1/1/0
//@ stdout: static_cast 2/2/0
//@ stdout: lvalue cast 3/3/0
//@ stdout: const alias 3/3/0
//@ stdout: variable 3/3/0
//@ stdout: reference 3/3/0
//@ stdout: member 2/2/0
//@ stdout: member initializer 9/9/0
//@ stdout: elements 3/3/0
//@ stdout: new 4/4/0
//@ stdout: default argument 3/3/0
//@ stdout: return 4/4/0
//@ stdout: lambda 2/2/0
//@ stdout: discarded 2/2/0
//@ stdout: loop 4/4/0
//@ stdout: template 6/6/0
//@ stdout: generic 2/2/0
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
// Each entry prints objects made/destroyed/destroyed where none lives.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d/%d/%d%s", name, made, gone, wrong, n ? "!" : "\n");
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
