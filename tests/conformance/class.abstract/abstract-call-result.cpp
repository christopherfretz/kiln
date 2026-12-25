// NOT THE END STATE, WP-6046: [basic.lval] a call of a function that returns
// an abstract class by value is a prvalue of that class, which is ill-formed
// unless the call is the operand of decltype. clang 22 and 19 accept it
// wherever the result needs no copy, and kiln follows them at both levels.
// g++ 14 and 16.1 reject every marked line
// (`cannot allocate an object of abstract type 'A'`). What WP-5869 rejects is
// what clang rejects too: see the other abstract-*.cpp here.
//@ std: c++20
//@ skip(gcc): g++ rejects the calls, as the standard says (WP-6046)
struct A {
  A();
  A(const A &);
  virtual void f() = 0;
};
A prvalue();
struct S {
  A member();
  static A static_member();
  A operator+(int);
};
struct W {
  operator A();
};
void ref(const A &);
void val(A);
template <class T> void deduced(T);
void u(bool b, S s, A (*p)(), A (S::*pm)(), A &a, W w) {
  prvalue();                              // g++: error
  s.member();                             // g++: error
  S::static_member();                     // g++: error
  s + 1;                                  // g++: error
  p();                                    // g++: error
  (s.*pm)();                              // g++: error
  w.operator A();                         // g++: error
  prvalue().f();                          // g++: error
  a = prvalue();                          // g++: error
  ref(prvalue());                         // g++: error
  val(prvalue());                         // g++: error
  val({prvalue()});                       // g++: error
  deduced(prvalue());                     // g++: error
  (void)(b ? prvalue() : prvalue());      // g++: error
  (void)sizeof(prvalue());                // g++: error
  (void)noexcept(prvalue());              // g++: error
  (void)({ prvalue(); });                 // g++: error
}
const A &reference = prvalue();           // g++: error
auto deduced_return() { return prvalue(); } // g++: error
struct B : A {
  B() : A(prvalue()) {}                   // g++: error
};
using Operand = decltype(prvalue());
