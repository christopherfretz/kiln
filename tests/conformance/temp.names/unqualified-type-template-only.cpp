// [class.derived.general], [basic.lookup.elab] Type-only lookup finds
// the class template whichever declaration ordinary lookup sees first.
//@ expect: compile-ok
//@ args: -std=gnu++23
//@ skip(clang): clang diagnoses the function template as a second candidate

namespace acme {
  template<class T> int Box(T);
  template<class T> struct Item {};
}
template<class T> struct Box {};
template<class T> int Item(T);
using namespace acme;

struct D : Box<int> {};
struct E : Item<int> {};
struct Box<int> x;
struct Item<int> y;

namespace other {
  struct Base {};
  template<class T> using Parent = Base;
}
template<class T> int Parent(T);
using namespace other;
struct F : other::Base { F() : Parent<int>() {} };
