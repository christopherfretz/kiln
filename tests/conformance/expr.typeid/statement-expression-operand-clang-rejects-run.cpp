//@ expect: run
//@ std: c++20
//@ skip(clang): builds the operand of an evaluated `typeid` a second time and fails there: a `for` over a range does not compile, a lambda that returns a value has the return type `void`, a handler does not see what it caught; 19 leaves an implicit destructor undefined
// WP-5656: the forms of statement-expression-operand-run.cpp that clang does not
// compile, with GCC's answers.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; struct D : P {};
P p; D d;
int runs, alive;
template<int K, int F> int f(int i) { ++runs; return i; }
template<int K, int F> struct X {
  int i;
  X(int i) : i(i) { ++runs; ++alive; }
  X(const X &x) : i(x.i) { ++runs; ++alive; }
  ~X() { --alive; }
};
template<int K, int F> struct M { X<K, F> x{1}; int j = f<K, F + 100>(1); };
template<int K, int F> struct R { int a[2]; const int *begin() const { ++runs; return a; } const int *end() const { ++runs; return a + 2; } };
P &at(int i) { return i == 1 ? static_cast<P &>(d) : p; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }

#define FORMS(K) \
  FORM(2, typeid(*({ M<K, 6> m; &at(m.x.i * m.j); }))) \
  FORM(2, typeid(*({ int k = 0; for (int i : R<K, 1>{one, 0}) k += i; &at(k); }))) \
  FORM(4, typeid(*({ int k = 0; for (R<K, 2> r{one, 0}; const auto &i : r) k += f<K, 3>(i); &at(k); }))) \
  FORM(1, typeid(at(({ [&](int i) { return f<K, 4>(i + one); }(0); })))) \
  FORM(1, typeid(at(({ [a = one](int i) { return f<K, 5>(i + a); }(0); })))) \
  FORM(2, typeid(*({ int k = 0; try { throw f<K, 6>(one); } catch (int i) { k = f<K, 7>(i); } &at(k); }))) \
  FORM(2, typeid(*({ int k = 0; try { throw X<K, 8>(one); } catch (const X<K, 8> &x) { k = f<K, 9>(x.i); } &at(k); })))
int bad, form;
#define FORM(n, e) { int r = runs; ++form; bool ok = isD(e); if ((!ok || runs - r != n || alive) && !bad) bad = form; }
#define ALL(K) form = 0; FORMS(K) if (bad) return bad;
int function(int one) { ALL(0) return 0; }
int by_ref(int one) { return [&] { ALL(1) return 0; }(); }
int by_copy(int one) { return [=] { ALL(2) return 0; }(); }
int generic(int one) { return [&](auto) { ALL(3) return 0; }(0); }
template<class T> int in_template(T one) { ALL(4 + sizeof(T)) return 0; }
int main() {
  const int r[]{function(1), by_ref(1), by_copy(1), generic(1), in_template(1), in_template('\1')};
  for (int i = 0; i < 6; ++i) if (r[i]) return 10 * i + r[i];
  return 0;
}
