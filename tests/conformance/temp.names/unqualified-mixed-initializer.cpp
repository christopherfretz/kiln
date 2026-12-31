// [class.base.init] Ordinary lookup finds the function template first.
// Kiln expects an initializer at '<'. Clang reports ambiguity at Parent.
//@ expect: compile-fail
//@ args: -std=gnu++23

namespace other {
  struct Base {};
  template<class T> using Parent = Base;
}
template<class T> int Parent(T);
using namespace other;
struct F : other::Base { F() : Parent<int>() {} };
