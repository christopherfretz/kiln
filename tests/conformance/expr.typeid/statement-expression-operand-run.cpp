//@ expect: run
//@ std: c++20
//@ args: -Wno-unevaluated-expression -Wno-potentially-evaluated-expression
// WP-5656: [expr.typeid]/3: a glvalue of polymorphic class type is evaluated,
// and so is the statement expression in it, though its type is known only at
// its end. The functions its body uses are defined, its variables instantiated,
// lambdas capture what it names, and each full-expression runs once. kiln
// failed with "reference to an unemitted local variable", left functions
// undefined, or read a reference that was never initialized.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; struct D : P {};
P p; D d;
int runs, alive;
// `K` is the context and `F` the form: nothing else uses the specialization.
template<int K, int F> int f(int i) { ++runs; return i; }
template<int K, int F> P &mk() { ++runs; return d; }
template<int K, int F> P &vr = mk<K, F>();
template<int K, int F> int vi = f<K, F>(1);
template<int K, int F> struct X {
  int i;
  X(int i) : i(i) { ++runs; ++alive; }
  X(const X &x) : i(x.i) { ++runs; ++alive; }
  ~X() { --alive; }
  int get() const { return i; }
  static inline P &r = mk<K, F>();
};
struct Two { int a, b; };
template<int K, int F> int da(int i = f<K, F>(2)) { return i; }
P &at(int i) { return i == 1 ? static_cast<P &>(d) : p; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }

// `one` is a local variable. The number of functions run is in the second column.
#define FORMS(K) \
  FORM(0, typeid(*({ &at(one); }))) \
  FORM(1, typeid(*({ f<K, 1>(one); &at(one); }))) \
  FORM(1, typeid(at(({ int k = f<K, 2>(one); k; })))) \
  FORM(0, typeid(*({ int k = one; P *q = &at(k); q; }))) \
  FORM(1, typeid(*({ X<K, 3> x(one); &at(x.get()); }))) \
  FORM(1, typeid(at(({ X<K, 4>(one).get(); })))) \
  FORM(2, typeid(at(({ X<K, 5> x(one); x; }).get()))) \
  FORM(1, typeid(*({ f<K, 7>(0); one; &at(one); }))) \
  FORM(2, typeid(at(({ int k = ({ f<K, 8>(one); }); ({ f<K, 9>(k); }); })))) \
  FORM(2, typeid(*({ int k = isD(typeid(at(f<K, 10>(one)))); &at(f<K, 11>(k)); }))) \
  FORM(1, typeid(*({ int k = isD(typeid(*({ f<K, 12>(one); &at(one); }))); &at(k); }))) \
  FORM(1, typeid(*({ if (one) f<K, 13>(one); else f<K, 14>(one); &at(one); }))) \
  FORM(1, typeid(*({ if (int k = one; f<K, 15>(k)) ; &at(one); }))) \
  FORM(3, typeid(*({ int k = 0; for (int i = f<K, 16>(0); i < 2; ++i) k += f<K, 17>(i); &at(k); }))) \
  FORM(3, typeid(*({ int k = 0; while (f<K, 18>(k) < 2) ++k; &at(k - one); }))) \
  FORM(2, typeid(*({ int k = 0; do ++k; while (f<K, 19>(k) < 2); &at(k - one); }))) \
  FORM(1, typeid(*({ switch (one) { case 1: f<K, 20>(one); break; default: f<K, 21>(one); } &at(one); }))) \
  FORM(2, typeid(*({ int k = one; again: if (f<K, 22>(k) == 1) { ++k; goto again; } &at(k - 1); }))) \
  FORM(2, typeid(*({ int k = 0; try { throw f<K, 32>(one); } catch (...) { k = one; goto out; } out: f<K, 33>(k); &at(k); }))) \
  FORM(1, typeid(*({ static X<K, 23> x(1); &at(x.get()); }))) \
  FORM(1, typeid(*({ const X<K, 24> &x = X<K, 24>(one); &at(x.get()); }))) \
  FORM(2, typeid(*({ Two s{f<K, 25>(one), f<K, 26>(2)}; auto [a, b] = s; &at(b - a); }))) \
  FORM(1, typeid(at(({ []() -> int { return f<K, 27>(1); }(); })))) \
  FORM(1, typeid(at(({ [&]() -> int { return f<K, 28>(one); }(); })))) \
  FORM(1, typeid(at(({ da<K, 29>(); }) - one))) \
  FORM(1, typeid(at(({ int (*q)(int) = f<K, 30>; q(one); })))) \
  FORM(1, typeid(at(({ int k = 5; (k = one, f<K, 31>(k)); })))) \
  FORM(0, typeid(*({ using A = int[one + 1]; &at(sizeof(A) == 2 * sizeof(int)); })))
// Initialized before `main`, once.
#define VARS(K) \
  FORM(0, typeid(*({ &vr<K, 40>; }))) \
  FORM(0, typeid(*({ P &r = vr<K, 41>; &r; }))) \
  FORM(0, typeid(at(({ vi<K, 42>; })))) \
  FORM(0, typeid(*({ &X<K, 43>::r; })))

int bad, form;
// `IN(...)` is the place of one form: a lambda of its own shows what each form captures.
#define FORM(n, e) { int r = runs, a = alive; ++form; bool ok = IN(isD(e)); if ((!ok || runs - r != n || alive - a != (form == 20)) && !bad) bad = form; }
#define ALL(K) form = 0; FORMS(K) VARS(K) if (bad) return bad;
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
int main() {
  if (runs != 12 * 4) return 200;
  const int r[]{function(1), parameter(1), in_template(1), in_template('\1'), by_ref(1), lambda_in_template(1),
                lambda_in_template('\1'), by_copy(1), nested(1), generic(1), generic_in_template(1), generic_in_template('\1')};
  for (int i = 0; i < 12; ++i) if (r[i]) return 40 + i;
  return alive == 12 ? 0 : 201;
}
