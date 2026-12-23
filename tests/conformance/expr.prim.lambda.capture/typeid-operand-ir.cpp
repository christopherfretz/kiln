//@ expect: ir
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -Wno-unevaluated-expression -Wno-potentially-evaluated-expression
// WP-5658: the closures of lambdas whose evaluated `typeid` names a local, and
// their layout, are clang's: an object is captured even where the result does
// not depend on it. Nothing is captured for an operand that is not a glvalue of
// polymorphic class type or a `typeid` that is itself unevaluated.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); int m; }; struct N { int i; };
P &g(int); N &h(int); P &id(P &); const std::type_info &use(const std::type_info &);
struct Two { int a, b; };
template<int N> struct Size { static int v; };

void refs(int n, P &r, const int c) {
  P q; Two two{1, 2}; auto [a, b] = two;
  auto l1 = [&] { use(typeid(g(n))); };
  auto l2 = [&] { use(typeid(q)); };
  auto l3 = [&] { use(typeid(r)); };
  auto l4 = [&] { use(typeid(g(b))); use(typeid(g(a))); };
  auto l5 = [&] { return [&] { use(typeid(g(n))); }; };
  auto l6 = [&](auto) { use(typeid(g(c))); };
  l1(); l2(); l3(); l4(); l5()(); l6(0);
  Size<sizeof(l1) * 100000 + sizeof(l2) * 10000 + sizeof(l3) * 1000 + sizeof(l4) * 100 + sizeof(l6)>::v = 1;
}
void copies(int n, P &r, const int c) {
  P q; Two two{1, 2}; auto [a, b] = two;
  auto l1 = [=] { use(typeid(g(n))); };
  auto l2 = [=] mutable { use(typeid(q)); };
  auto l3 = [=] { use(typeid(id(const_cast<P &>(r)))); };
  auto l4 = [=] { use(typeid(g(b))); };
  auto l5 = [=] { return [=] { use(typeid(g(n))); }; };
  auto l6 = [=](auto) { use(typeid(g(c))); };
  l1(); l2(); l3(); l4(); l5()(); l6(0);
  Size<sizeof(l1) * 100000 + sizeof(l2) * 1000 + sizeof(l3) * 10 + sizeof(l4) + sizeof(l6)>::v = 1;
}
void nothing(int n, N m) {
  auto l1 = [&] { use(typeid(h(n))); use(typeid(m)); use(typeid(&n)); };
  auto l2 = [=] { return sizeof(typeid(g(n))) + alignof(decltype(typeid(g(n)))); };
  auto l3 = [&](auto) { return sizeof(typeid(g(n))); };
  l1(); l2(); l3(0);
  Size<sizeof(l1) * 100 + sizeof(l2) * 10 + sizeof(l3)>::v = 1;
}
struct C : P {
  P mem;
  void f() {
    auto l1 = [&] { use(typeid(*this)); };
    auto l2 = [&] { use(typeid(mem)); };
    auto l3 = [=, *this] mutable { use(typeid(mem)); };
    auto l4 = [&] { return [&] { use(typeid(*this)); }; };
    auto l5 = [&] { return sizeof(typeid(*this)); };
    l1(); l2(); l3(); l4()(); l5();
    Size<sizeof(l1) * 10000 + sizeof(l2) * 1000 + sizeof(l3) * 10 + sizeof(l5)>::v = 1;
  }
};
void call(C &c) { c.f(); }
struct D : P {
  template<class T> void f(int n, const P &r) {
    auto l1 = [&] { use(typeid(*this)); };
    auto l2 = [&](auto) { auto l = [=] { use(typeid(g(n))); }; l(); Size<sizeof(l)>::v = 1; };
    auto l3 = [=](auto) { [&](auto) { use(typeid(r)); use(typeid(me())); }(0); };
    l1(); l2(0); l3(0);
    Size<sizeof(l1) * 10000 + sizeof(l2) * 100 + sizeof(l3)>::v = 1;
  }
  P &me();
};
template void D::f<int>(int, const P &);
