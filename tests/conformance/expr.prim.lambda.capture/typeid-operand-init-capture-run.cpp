//@ expect: run
//@ std: c++20
//@ args: -Wno-unevaluated-expression -Wno-potentially-evaluated-expression
//@ skip(clang): rejects these programs: it builds a lambda in the operand of an evaluated `typeid` again with the return type `void`
// WP-5656: [expr.typeid]/3: the operand of a `typeid` is evaluated when it is a
// glvalue of polymorphic class type, though that is known only at its end. The
// initializer of a capture is part of the lambda-expression, not of its body, and
// is evaluated with it ([expr.prim.lambda.capture]/6, /15): what it names is
// odr-used, captured by the lambdas around the `typeid`, and instantiated. kiln
// failed with "reference to an unemitted local variable", left functions
// undefined, or read a reference that was never initialized. GCC accepts.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; struct D : P {};
P p; D d;
int runs, alive;
// `K` is the context and `F` the form: nothing else uses the specialization.
template<int K, int F> int f(int i) { ++runs; return i; }
template<int K, int F> P &mk() { ++runs; return d; }
template<int K, int F> P &vr = mk<K, F>();
template<int K, int F> int vi = f<K, F>(1);
template<int K, int F> int da(int i = f<K, F>(2)) { return i; }
template<int K, int F> struct X {
  int i;
  X(int i) : i(i) { ++runs; ++alive; }
  X(const X &x) : i(x.i) { ++runs; ++alive; }
  ~X() { --alive; }
};
struct Plain { int i; };
P &at(int i) { return i == 1 ? static_cast<P &>(d) : p; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }
int sum(int a, int b) { return a + b; }

// `one` is a local variable. The number of functions run is in the second column.
#define FORMS(K) \
  FORM(0, typeid(at([m = one] { return m; }()))) \
  FORM(0, typeid(at([&m = one] { return m; }()))) \
  FORM(0, typeid(at([m{one}] { return m; }()))) \
  FORM(0, typeid(*[q = &at(one)] { return q; }())) \
  FORM(0, typeid([&r = at(one)]() -> P & { return r; }())) \
  FORM(0, typeid([m = one]() -> P & { return at(m); }())) \
  FORM(0, typeid(([m = one] { }(), at(one)))) \
  FORM(1, typeid(at([m = f<K, 1>(one)] { return m; }()))) \
  FORM(1, typeid(at([m = da<K, 2>(), n = one] { return m - n; }()))) \
  FORM(2, typeid(at([a = f<K, 3>(one), b = f<K, 4>(0)] { return a + b; }()))) \
  FORM(2, typeid(at([a = [b = f<K, 5>(one)] { return f<K, 6>(b); }()] { return a; }()))) \
  FORM(1, typeid(at([a = isD(typeid(at(f<K, 7>(one))))] { return a; }()))) \
  FORM(1, typeid(at([a = isD(typeid(at([b = f<K, 8>(one)] { return b; }())))] { return a; }()))) \
  FORM(1, typeid(at([a = ({ int k = f<K, 9>(one); k; })] { return a; }()))) \
  FORM(1, typeid(at(({ [a = f<K, 10>(one)] { return a; }(); })))) \
  FORM(1, typeid(at([x = X<K, 11>(one)] { return x.i; }()))) \
  FORM(1, typeid(at([x = X<K, 12>(one), y = x0] { return x.i * y.i; }()))) \
  FORM(0, typeid(at([x0] { return x0.i; }()))) \
  FORM(0, typeid(at([=] { return x0.i; }()))) \
  FORM(2, typeid(at([y = X<K, 13>(f<K, 14>(one)).i] { return y; }()))) \
  FORM(1, typeid(at([](int i) { return f<K, 15>(i); }(1)))) \
  FORM(1, typeid(at([m = one](auto i) { return f<K, 16>(m + i); }(0)))) \
  FORM(0, typeid(at(sum([m = one] { return m; }(), [&m = one] { return m - 1; }()))))
// Initialized before `main`, once.
#define VARS(K) \
  FORM(0, typeid(*[q = &vr<K, 40>] { return q; }())) \
  FORM(0, typeid([&q = vr<K, 41>]() -> P & { return q; }())) \
  FORM(0, typeid(at([m = vi<K, 42>] { return m; }()))) \
  FORM(0, typeid(at([&m = vi<K, 43>] { return m; }())))

int bad, form;
// `IN(...)` is the place of one form: a lambda of its own shows what each form captures.
#define FORM(n, e) { int r = runs, a = alive; ++form; bool ok = IN(isD(e)); if ((!ok || runs - r != n || alive != a) && !bad) bad = form; }
#define ALL(K) form = 0; Plain x0{1}; FORMS(K) VARS(K) if (bad) return bad;
#define IN(...) __VA_ARGS__
int function(int one) { ALL(0) return 0; }
int parameter(int i) { return [](auto one) { ALL(6) return 0; }(i); }
template<class T> int in_template(T one) { ALL(4 + sizeof(T)) return 0; }
#undef IN
#define IN(...) [&] { return __VA_ARGS__; }()
int by_ref(int one) { ALL(1) return 0; }
template<class T> int lambda_in_template(T one) { ALL(20 + sizeof(T)) return 0; }
#undef IN
#define IN(...) [=] { return __VA_ARGS__; }()
int by_copy(int one) { ALL(2) return 0; }
#undef IN
#define IN(...) [&] { return [=] { return __VA_ARGS__; }(); }()
int nested(int one) { ALL(3) return 0; }
#undef IN
#define IN(...) [&](auto) { return __VA_ARGS__; }(0)
int generic(int one) { ALL(4) return 0; }
template<class T> int generic_in_template(T one) { ALL(30 + sizeof(T)) return 0; }

// A pack of captures.
template<int K, class... T> int pack(T... t) {
  int r = runs;
  if (!isD(typeid(at([... m = t] { return (0 + ... + m); }())))) return 1;
  if (!isD(typeid(at([... m = f<K, sizeof(T)>(t)] { return (0 + ... + m); }())))) return 2;
  if (!isD(typeid(at([&... m = t] { return (0 + ... + m); }())))) return 3;
  if (runs - r != sizeof...(T)) return 4;
  return [&] { return isD(typeid(at([... m = t] { return (0 + ... + m); }()))) ? 0 : 5; }();
}
struct C : P {
  int one = 1;
  bool star() { return [&] { return isD(typeid(at([m = this] { return m->one; }()))); }(); }
  bool copy() { return [&] { return isD(typeid(at([m = *this] { return m.one; }()))); }(); }
  bool member() { return [=, this] { return isD(typeid(at([m = one, &n = one] { return m * n; }()))); }(); }
};
int main() {
  if (runs != 12 * 4) return 200;
  const int r[]{function(1), parameter(1), in_template(1), in_template('\1'), by_ref(1), lambda_in_template(1),
                lambda_in_template('\1'), by_copy(1), nested(1), generic(1), generic_in_template(1), generic_in_template('\1')};
  for (int i = 0; i < 12; ++i) if (r[i]) return 40 + i;
  if (alive) return 201;
  if (int r = pack<30>(1) + pack<31>(0, 1L) + pack<32>('\0', 1, 0L)) return 60 + r;
  C c;
  return c.star() && c.copy() && c.member() ? 0 : 202;
}
