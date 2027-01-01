// [temp.names] Ordinary lookup finds the class or alias template first.
//@ expect: compile-ok
//@ args: -std=gnu++23
//@ skip(clang): clang diagnoses the function template as a second candidate

namespace acme {
  template<class T> int Box(T);
  template<class T> int Parent(T);
}
template<class T> struct Box {};
struct Base { Base() {} };
template<class T> using Parent = Base;
using namespace acme;
struct D : Box<int> {};
struct Box<int> x;
struct G { friend struct Box<int>; };
struct F : Base { F() : Parent<int>() {} };
