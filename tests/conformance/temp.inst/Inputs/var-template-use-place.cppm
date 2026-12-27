module;
extern "C" [[noreturn]] void _Exit(int);
export module use_place;
export using ::_Exit;
// var-template-use-place.h's entities, attached to this module.
export {
inline int made[100], gone[100];
template<int N> struct T { int id; T() : id(N) { ++made[N]; } ~T() { ++gone[N]; } };
struct M {
  template<class X> static X m;
  template<class X> static X i;
  template<class X> static X b;
};
}
template<class X> X M::b;
export {
template<class X> X d = X();
template<auto *P> struct A { static int f() { return P->id; } };
#include "var-template-use-place-defs.h"
}
#include "var-template-use-place-late.h"
