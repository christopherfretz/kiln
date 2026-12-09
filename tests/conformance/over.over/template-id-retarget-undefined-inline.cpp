// [over.over]/1, /3, [temp.inst]/5, [basic.def.odr]/3, /7: retargeting an
// early-resolved `&f<int>` away from an undefined inline function template
// must not mark the early specialization odr-used or emit `-Wundefined-inline`
// (at top level or inside a template).
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wall -Wextra -Werror=undefined-inline
namespace A {
template<class T> inline int f(T);
}
namespace B {
template<class T, class U> int f(T, U) { return 2; }
}
using namespace A;
using namespace B;
int (*p)(int, long) = &f<int>;
template<class P> P use() {
  P q = &f<int>;
  return q;
}
auto x = use<int (*)(int, long)>();
