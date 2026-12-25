// [expr.prim.lambda.capture]/6: a reference init-capture declares a
// reference variable whose lifetime ends with the closure object's, so by
// [class.temporary]/6 a temporary bound to it lives as long as the
// closure object: every form that designates the temporary, and a by-copy
// init-capture of an aggregate whose reference member binds one. It was
// destroyed at the end of the variable's initializer. Each line prints the
// use, then the variable declared after the closure (20), the temporary,
// and the one declared before it (10).
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 16.1 destroys the temporary early behind a member access, a subscript or a comma, and rejects a braced reference init-capture
extern "C" int printf(const char *, ...);
// Counts constructions and destructions: every object is destroyed
// exactly once.
int made, gone, twice;
struct Y {
  int v;
  Y *self;
  Y(int v) : v(v), self(this) { ++made; }
  Y(const Y &o) : v(o.v), self(this) { ++made; }
  ~Y() {
    if (self != this) ++twice;
    self = nullptr;
    ++gone;
    printf("~%d ", v);
  }
};
Y mk(int i) { return Y(i); }
void check() { printf("%s|\n", made == gone && twice == 0 ? "" : "COUNT "); }
struct D : Y { D(int v) : Y(v) {} };
D mkd(int i) { return D(i); }
struct M { Y m; };
M mkm(int i) { return M{Y(i)}; }
struct R { Y a[2]; };
R mkr(int i) { return R{{Y(i), Y(i + 1)}}; }
using A2 = Y[2];
struct Agg { const Y &r; };
struct Agg2 { const Y &r; const Y &q; };
struct P { Y b; P(int i) : b(i) {} virtual ~P() {} };
struct Q : P { Q(int i) : P(i) {} };
struct Conv { operator Y() const { return Y(7); } };
const Y &id(const Y &y) { return y; }
bool t = true, f = false;
#define T(use, ...)                                                            \
  {                                                                            \
    {                                                                          \
      Y a(10);                                                                 \
      auto l = [__VA_ARGS__] { printf("use%d ", use); };                       \
      Y b(20);                                                                 \
      l();                                                                     \
    }                                                                          \
    check();                                                                   \
  }
int main() {
  T(z.v, &z = static_cast<const Y &>(mk(1)))
  T(z.v, &z = static_cast<const Y &&>(mk(2)))
  T(z.v, &z = (const Y &)mk(3))
  T(z.v, &z(static_cast<const Y &>(mk(4))))
  T(z.v, &z{static_cast<const Y &>(mk(5))})
  T(z.v, &z = const_cast<Y &>(static_cast<const Y &>((mk(6)))))
  T(z.v, &z = reinterpret_cast<const Y &>(static_cast<const Y &>(mk(7))))
  T(z.b.v, &z = dynamic_cast<const Q &>(static_cast<const P &>(Q(8))))
  T(z.v, &z = static_cast<const Y &>(mkd(9)))
  T(z.v, &z = static_cast<const M &>(mkm(11)).m)
  T(z.v, &z = static_cast<const Y &>(mkm(12).m))
  T(z, &z = static_cast<const Y &>(mk(13)).v)
  T(z.v, &z = static_cast<const M &>(mkm(14)).*&M::m)
  T(z.v, &z = static_cast<const Y &>(mkr(15).a[1]))
  T(z.v, &z = static_cast<const R &>(mkr(17)).a[1])
  T(z[1].v, &z = static_cast<const A2 &>(A2{Y(30), Y(31)}))
  T(z.v, &z = t ? static_cast<const Y &>(mk(32)) : static_cast<const Y &>(mk(33)))
  T(z.v, &z = f ? static_cast<const Y &>(mk(34)) : static_cast<const Y &>(mk(35)))
  T(z.v, &z = (mk(36), static_cast<const Y &>(mk(37))))
  T(z.v, &z = static_cast<const Y &>(Conv{}))
  T(z.r.v, &z = static_cast<const Agg &>(Agg{mk(38)}))
  T(z.r.v, z = Agg{mk(39)})
  T(z.r.v + z.q.v, z{Agg2{mk(40), mk(41)}})
  T(z(), z = [&w = static_cast<const Y &>(mk(42))] { return w.v; })
  T(z.v + y.v, &z = static_cast<const Y &>(mk(43)), &y = static_cast<const Y &>(mk(44)))
  T(z.v + y.v + a.v, a, &z = static_cast<const Y &>(mk(45)), y = mk(46))
  T(z.v + a.v, &, &z = static_cast<const Y &>(mk(47)))
  // Not extended: the reference comes out of a function or a member.
  T(0, &z = id(mk(48)))
  T(0, &z = Agg{mk(49)}.r)
  // A copy, and a parenthesized aggregate initialization ([dcl.init]).
  T(z.v, z = static_cast<const Y &>(mk(50)))
  T(0, z = Agg(mk(51)))
}
