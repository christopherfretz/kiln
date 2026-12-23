//@ expect: run
//@ std: c++20
//@ args: -Wno-unevaluated-expression -Wno-potentially-evaluated-expression -Wno-vla-extension -Wno-null-dereference
// WP-5656: the bounds of a variable length array (GNU) in the operand of an evaluated
// `typeid` ([expr.typeid]/3) are evaluated: a lambda captures what they name. kiln
// failed with "reference to an unemitted local variable".
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; struct D : P {};
P p; D d;
template<int K, int F> int f(int i) { return i; }
P &at(unsigned long i) { return i == 12 ? static_cast<P &>(d) : p; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }
int bad, form;
#define FORM(e) ++form; if (!IN(isD(e)) && !bad) bad = form;
#define FORMS(K) form = 0; \
  FORM(typeid(at(sizeof(int[three])))) \
  FORM(typeid(at(sizeof(char[three][three + 1])))) \
  FORM(typeid(at(sizeof(int[f<K, 1>(three)])))) \
  FORM(typeid(at((char *)((int(*)[three])array + 1) - array))) \
  FORM(typeid(at(({ int b[three]; sizeof(b); })))) \
  FORM(typeid(at(({ int b[f<K, 2>(three)]; sizeof(b); })))) \
  FORM(typeid(at(({ using A = int[f<K, 3>(three)]; sizeof(A); })))) \
  FORM(typeid(at(({ typedef int A[three]; A b; sizeof(b) + sizeof(A) - sizeof(int[three]); })))) \
  FORM(typeid(at(({ int (*q)[three] = 0; sizeof(*q); })))) \
  if (bad) return bad;
#define IN(...) __VA_ARGS__
int function(int three) { char array[24]; FORMS(0) return 0; }
#undef IN
#define IN(...) [&] { return __VA_ARGS__; }()
int by_ref(int three) { char array[24]; FORMS(1) return 0; }
#undef IN
#define IN(...) [=] { return __VA_ARGS__; }()
int by_copy(int three) { char array[24]; FORMS(2) return 0; }
#undef IN
#define IN(...) [&](auto) { return __VA_ARGS__; }(0)
// `sizeof(int[f<3, 1>(three)])` alone does not define `f<3, 1>` in a generic lambda, without
// `typeid` either; nor does GCC.
int generic(int three) { char array[24]; f<3, 1>(1); FORMS(3) return 0; }
// GCC: "sorry, unimplemented", in a lambda without `typeid` too.
int by_pointer(int three) {
  int (*q)[three] = 0;
  return [&] { return isD(typeid(at(sizeof(*q)))) ? 0 : 1; }();
}
int main() {
  const int r[]{function(3), by_ref(3), by_copy(3), generic(3)};
  for (int i = 0; i < 4; ++i) if (r[i]) return 40 * i + r[i];
  return by_pointer(3) ? 200 : 0;
}
