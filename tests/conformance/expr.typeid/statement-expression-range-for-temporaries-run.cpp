//@ expect: run
//@ std: c++23
//@ skip(clang): 19 and 22 destroy these temporaries before the loop in a template, `typeid` or not
// WP-5656: [class.temporary]/7 (C++23, P2718R0): the temporaries of a
// for-range-initializer live until the loop ends, also in a statement expression in
// the operand of an evaluated `typeid`, which is parsed as an unevaluated operand.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; struct D : P {};
P p; D d;
int alive;
struct R {
  int a[2]{1, 1};
  R() { ++alive; }
  ~R() { --alive; }
  const R &self() const { return *this; }
  const int *begin() const { return a; }
  const int *end() const { return a + 2; }
};
P &at(int i) { return i == 2 ? static_cast<P &>(d) : p; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }
#define LOOP isD(typeid(*({ int k = 0; for (int i : R().self()) k += i * alive; &at(k); })))
template<class T> bool in_template() { return LOOP; }
int main() {
  if (!LOOP) return 1;
  if (![&] { return LOOP; }()) return 2;
  if (![](auto) { return LOOP; }(0)) return 3;
  if (!in_template<int>() || !in_template<long>()) return 4;
  return alive;
}
