//@ expect: run
//@ std: c++20
//@ args: -Wno-unevaluated-expression -Wno-potentially-evaluated-expression
// WP-5656: a `throw` in the operand of an evaluated `typeid` ([expr.typeid]/3)
// uses the destructor and the copy constructor of the exception object
// ([except.throw]/5). kiln left the destructor of a class template specialization
// undefined where the operand throws an lvalue.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; P p;
int copied, destroyed;
template<int F> struct X {
  X() = default;
  X(const X &) { ++copied; }
  ~X() { ++destroyed; }
};
template<int F> X<F> &one = *new X<F>;
int one_is = 1;
#define CAUGHT(...) try { (void)typeid(__VA_ARGS__); return __LINE__; } catch (...) {}
int function() {
  CAUGHT(*({ if (one_is) throw one<1>; &p; }))
  CAUGHT(one_is ? throw one<2> : p)
  CAUGHT(one_is ? (throw one<3>, p) : p)
  CAUGHT(*({ if (one_is) throw X<4>(); &p; }))
  return 0;
}
template<class T> int in_template() {
  CAUGHT(*({ if (one_is) throw one<5>; &p; }))
  CAUGHT(one_is ? throw one<6> : p)
  CAUGHT(*({ if (one_is) throw one<10 + sizeof(T)>; &p; }))
  return 0;
}
int main() {
  if (int r = function()) return r;
  if (copied != 3 || destroyed != 4) return 1;
  if (int r = in_template<int>() + in_template<char>()) return r;
  return copied == 9 && destroyed == 10 ? 0 : 2;
}
