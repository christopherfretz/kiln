//@ expect: run
//@ std: c++20
//@ args: -Wno-unevaluated-expression -Wno-potentially-evaluated-expression
//@ skip(clang): 19 and 22 leave the functions a member of the local class calls undefined, but in a template
// WP-5656: the members of a local class in the operand of an evaluated `typeid` are
// functions of their own, whose bodies are evaluated ([basic.def.odr]/2). GCC does
// not allow a type to be defined in a `typeid`.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; struct D : P {};
P p; D d;
template<int K, int F> int f() { return F; }
template<int K, int F> int &vr = *new int(F);
P &at(int i) { return i == 6 ? static_cast<P &>(d) : p; }
bool isD(const std::type_info &t) { return &t == &typeid(D); }
#define FORMS(K) \
  if (!isD(typeid(*({ struct L { int h() { int k = f<K, 2>(); return vr<K, 4> + k; } }; &at(L().h()); })))) return 1; \
  if (!isD(typeid(*({ struct L { int m = f<K, 5>(), k = vr<K, 1>; }; &at(L().m + L().k); })))) return 2; \
  if (!isD(typeid(*({ struct L { struct M { int h() { return f<K, 6>(); } }; }; &at(typename L::M().h()); })))) return 3;
int function() { FORMS(0) return 0; }
int in_lambda(int n) { return [&] { FORMS(1) return n; }(); }
template<class T> int in_template() { FORMS(1 + sizeof(T)) return 0; }
int main() { return function() + in_lambda(0) + in_template<int>() + in_template<char>(); }
