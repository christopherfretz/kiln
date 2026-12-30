// [temp.inst]/5, [dcl.fct.default]: checking an unused conversion
// does not require either body, even at the end of the unit.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 instantiate the constructor and destructor here
struct P;
template<class T> struct Hold {
  constexpr Hold(decltype(nullptr)) { (void)sizeof(T); }
  constexpr ~Hold() { (void)sizeof(T); }
};
void accept(Hold<P> p = nullptr);
struct Holder { Hold<P> value = nullptr; Holder(); ~Holder(); };
