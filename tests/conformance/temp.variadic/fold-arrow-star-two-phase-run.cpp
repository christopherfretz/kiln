// [temp.variadic]/11, [temp.dep.candidate]/1: accepted controls for binary
// `->*` folds (definition-context lookup, ADL, partial instantiation, empty
// and single-element packs, array decay) and confirmation that comma (`,`),
// compound-assignment (`+=`) and `.*` folds obey the same rules (WP-3842).
//@ expect: run
//@ strict-diags
namespace adl_ns {
struct D { int v; };
struct C { D d; int i; };
} // namespace adl_ns

struct D { int v; };
struct C { D d; int i; };
struct Inner { int w; };
struct Outer { Inner in; };

namespace lib {
// Declared before the templates: visible at definition.
int operator->*(const D& d, int C::*) { return d.v + 10; }
int operator->*(const int* p, const D& d) { return *p + d.v + 20; }
int operator,(const D& a, const D& b) { return a.v + b.v + 100; }
D& operator+=(D& a, long x) { a.v += int(x) * 10; return a; }

template <class T, class... X>
auto lfold_pm(T* p, X T::*... m) { return (p ->* ... ->* m); }

template <class U, class X, class... Ts>
auto rfold_pm(X U::* m, Ts*... ps) { return (ps ->* ... ->* m); }

template <class T> struct Box {
  template <class... X> static auto f(T* p, X T::*... m) {
    return (p ->* ... ->* m);
  }
};

template <class... X> struct Box2 {
  template <class T> static auto f(T* p, X T::*... m) {
    return (p ->* ... ->* m);
  }
};

template <class... Ts> auto comma_fold(Ts... xs) { return (xs, ...); }
template <class T, class... Ts> auto addassign_fold(T& a, Ts... xs) { return (a += ... += xs); }
template <class T, class... X> auto dotstar_fold(T& o, X... m) { return (o .* ... .* m); }

// Better overloads declared AFTER the templates: must NOT be selected.
int operator->*(D&, int C::*) { return -1; }
int operator->*(int*, D&) { return -4; }
int operator,(D&, D&) { return -2; }
D& operator+=(D& a, int) { a.v = -3; return a; }
} // namespace lib

namespace adl_ns {
// Declared after the templates, in an associated namespace: found by ADL.
int operator->*(D& d, int C::*) { return d.v + 30; }
int operator->*(int* p, D& d) { return *p + d.v + 40; }
int operator,(D& a, D& b) { return a.v + b.v + 200; }
D& operator+=(D& a, int x) { a.v += x; return a; }
} // namespace adl_ns

int main() {
  C c{{5}, 99};
  int i = 7;
  // Definition-context `operator->*` found (late non-ADL overload ignored).
  if (lib::lfold_pm(&c, &C::d, &C::i) != 15) return 1;
  if (lib::rfold_pm(&C::d, &i, &c) != 32) return 2;
  if (lib::Box<C>::f(&c, &C::d, &C::i) != 15) return 3;
  if (lib::Box2<D, int>::f(&c, &C::d, &C::i) != 15) return 4;
  // Empty and single-element packs.
  if (lib::lfold_pm(&c) != &c) return 5;
  if (lib::lfold_pm(&c, &C::d).v != 5) return 6;
  // Array decays to pointer in left binary `->*` fold.
  C arr[1] = {{{8}, 0}};
  if (lib::lfold_pm(arr, &C::d, &C::i) != 18) return 7;
  // ADL-found `operator->*` declared after the template.
  adl_ns::C ac{{4}, 0};
  if (lib::lfold_pm(&ac, &adl_ns::C::d, &adl_ns::C::i) != 34) return 8;
  if (lib::rfold_pm(&adl_ns::C::d, &i, &ac) != 51) return 9;
  // Comma fold: definition-context wins over better late overload; ADL works.
  D d1{2}, d2{3};
  if (lib::comma_fold(d1, d2) != 105) return 10;
  adl_ns::D ad1{2}, ad2{3};
  if (lib::comma_fold(ad1, ad2) != 205) return 11;
  // Compound-assignment fold: definition-context (`long`) wins over late `int`; ADL works.
  D da{1};
  lib::addassign_fold(da, 2, 3);
  if (da.v != 51) return 12;
  adl_ns::D ada{1};
  lib::addassign_fold(ada, 2, 3);
  if (ada.v != 6) return 13;
  // `.*` fold (not overloadable; built-in member access chain).
  Outer out{{42}};
  if (lib::dotstar_fold(out, &Outer::in, &Inner::w) != 42) return 14;
  return 0;
}
