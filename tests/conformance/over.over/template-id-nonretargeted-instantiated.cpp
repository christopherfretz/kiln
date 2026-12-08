// [over.over]/1, /3, [temp.inst]/5: a non-retargeted `&f<int>` inside a
// template still odr-uses and instantiates the early specialization `A::f<int>`.
//@ expect: compile-fail
namespace A {
template<class T> constexpr int f(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
}
namespace B {
template<class T, class U> constexpr int f(T, U) { return 2; }
}
using namespace A;
using namespace B;
template<class P> constexpr P use() {
  P p = &f<int>;
  return p;
}
int main() {
  auto p = use<int (*)(int)>();
  return p(1);
}
