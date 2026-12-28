// The destructor of a `const` object sees the value of the fold outside a constant context, and is not
// registered when it reads only that; an array that has no value then, and any other object, is.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
int log;
struct G { double d = 1.0 / 0.0; int n = 1 + ice(); constexpr ~G() { if (n != 1) ++log; } };
struct H { double d; int n; constexpr H(double x) : d(x), n(1 + ice()) {} constexpr ~H() { if (n != 1) ++log; } };
struct Q { double d; constexpr Q(double x) : d(x) {} constexpr ~Q() { if (__builtin_is_constant_evaluated() && d != 1) ++log; } };
extern const G dflt;
const G dflt;
extern const H ctor, constant;
const H ctor(1.0 / 0.0);
const H constant(1.0);
template <int N> const H instance(1.0 / N);
extern const H list[2];
const H list[2] = {1.0, 0.0 / 0.0};
struct M { static const H m; };
const H M::m(1.0 / 0.0);
inline int local() { static const H l(1.0 / 0.0); static H other(1.0 / 0.0); return l.n + other.n; }
extern const Q in_dtor;
const Q in_dtor(1.0 / 0.0);
G variable;
extern const G array[2];
const G array[2];
int main() {
  return dflt.n + ctor.n + constant.n % 90 + instance<0>.n + list[1].n + M::m.n + local() + variable.n + array[1].n;
}
