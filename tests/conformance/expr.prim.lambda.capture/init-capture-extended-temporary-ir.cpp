// [expr.prim.lambda.capture]/6, [class.temporary]/6, [basic.start.static]:
// the temporary a reference init-capture binds in a variable of static
// storage duration is an object of its own (`_ZGR<var>_`), whose
// destructor is registered; a closure that refers to a constant one is
// constant-initialized, and one that needs a constructor call is
// initialized dynamically, as before. An automatic one is destroyed at the
// end of the variable's scope. Compared with clang's IR.
//@ expect: ir
//@ std: c++20
struct Y { int v; Y(int); ~Y(); };
struct Agg { const Y &r; };
struct Int { const int &r; };
auto dyn = [&z = static_cast<const Y &>(Y(1))] { return z.v; };
auto con = [&z = static_cast<const int &>(2)] { return z; };
auto agg = [z = Agg{Y(3)}] { return z.r.v; };
auto agg_con = [z = Int{4}] { return z.r; };
constexpr auto cx = [&z = static_cast<const int &>(5)] { return z; };
const auto &ref = [&z = static_cast<const Y &>(Y(6))] { return z.v; };
int plain = [&z = static_cast<const int &>(8)] { return z; }();
template <class T> int inst() {
  static auto l = [&z = static_cast<const Y &>(Y(sizeof(T)))] { return z.v; };
  return l();
}
void use(int);
int f(int i) {
  static auto s = [&z = static_cast<const Y &>(Y(9))] { return z.v; };
  auto l = [&z = static_cast<const Y &>(Y(i)), &w = static_cast<const int &>(i + 1)] {
    return z.v + w;
  };
  auto c = [&z = i ? static_cast<const Y &>(Y(10)) : static_cast<const Y &>(Y(11))] {
    return z.v;
  };
  use(l());
  return s() + c() + dyn() + con() + agg() + agg_con() + cx() + ref() +
         inst<char>() + inst<int>();
}
