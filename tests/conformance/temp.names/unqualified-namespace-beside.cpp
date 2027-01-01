// [temp.names] A namespace has the same name as the template.
//@ expect: compile-ok
//@ args: -std=gnu++23
//@ skip(clang): clang diagnoses the namespace as a second candidate

namespace acme {
  namespace Box {}
  namespace Parent {}
}
template<class T> struct Box {};
struct Base { Base() {} };
template<class T> using Parent = Base;
using namespace acme;
struct D : Box<int> {};
struct Box<int> x;
struct G { friend struct Box<int>; };
struct F : Base { F() : Parent<int>() {} };
