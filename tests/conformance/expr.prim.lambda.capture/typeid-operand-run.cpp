//@ expect: run
//@ std: c++20
// WP-5658: [expr.prim.lambda.capture]/7-8: a variable, a structured binding or
// `this` named by the operand of an evaluated `typeid` is odr-used and so
// captured by the lambdas around it. kiln reported "reference to an unemitted
// local variable", or for `this` compiled a program that crashed.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} int m = 1; }; struct D : P { int k = 5; };
D d; P p;
P &g(int i) { return i == 5 ? static_cast<P &>(d) : p; }
P &id(P &x) { return x; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }

int by_default(int five, P &ref, int &iref) {
  int n = five; const int c = five; int arr[2] = {0, five}; D obj; P &r = obj; struct Two { int a, b; } two{0, five};
  auto [a, b] = two; auto &[ra, rb] = two;
  int bad = 0, i = 1;
  auto check = [&](bool ok) { if (!ok && !bad) bad = i; ++i; };
  check([&] { return isD(typeid(g(n))); }());
  check([=] { return isD(typeid(g(n))); }());
  check([&] { return isD(typeid(g(c))); }());
  check([=] { return isD(typeid(g(arr[1]))); }());
  check([&] { return isD(typeid(r)); }());
  check([&] { return isD(typeid(ref)); }());
  check([=] { return &typeid(ref) == &typeid(P); }());  // the copy is a P
  check([&] { return isD(typeid(g(iref))); }());
  check([=] { return isD(typeid(g(iref))); }());
  check([&] { return isD(typeid(g(b))); }());
  check([=] { return isD(typeid(g(b))); }());
  check([&] { return isD(typeid(g(rb))); }());
  check([&] { return isD(typeid(obj)); }());
  check([=] { return isD(typeid(id(const_cast<D &>(obj)))); }());
  check([&] { return [&] { return isD(typeid(g(n))); }(); }());
  check([=] { return [&] { return isD(typeid(g(n))); }(); }());
  check([&] { return [=] { return isD(typeid(g(n))); }(); }());
  check([&](auto) { return isD(typeid(g(n))); }(0));
  check([=](auto) { return [&](auto) { return isD(typeid(g(n))); }(0); }(0));
  check([&, n] { return isD(typeid(g(n + iref - five))); }());
  check([n] { return isD(typeid(g(n))); }());
  check([&](auto) { return isD(typeid(g(c))); }(0));
  return bad;
}
template<class T> bool in_template(T five) {
  int n = 5; T t = five;
  return [&] { return isD(typeid(g(n))) && isD(typeid(g(t))); }() && [=](auto) { return isD(typeid(g(n))) && isD(typeid(g(t))); }(0);
}
struct C : P {
  D mem; D *ptr = &mem;
  C &me() { return *this; }
  bool star() { return [&] { return &typeid(*this) == &typeid(C); }(); }
  bool star_copy() { return [=] { return &typeid(*this) == &typeid(C); }(); }
  bool member() { return [&] { return isD(typeid(id(mem))); }(); }
  bool call() { return [&] { return &typeid(me()) == &typeid(C); }(); }
  bool pointer() { return [&] { return [&](auto) { return isD(typeid(*ptr)); }(0); }(); }
  template<class T> bool tmpl() { return [&] { return &typeid(*this) == &typeid(C) && isD(typeid(g(mem.k))); }(); }
};
int main() {
  if (int bad = by_default(5, d, d.k)) return bad;
  if (!in_template(5) || !in_template(5L)) return 50;
  C c;
  return !c.star() ? 51 : !c.star_copy() ? 52 : !c.member() ? 53 : !c.call() ? 54 : !c.pointer() ? 55 : !c.tmpl<int>() ? 56 : 0;
}
