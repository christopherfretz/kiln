// [temp.inst]/5: a constructor and destructor that use sizeof directly
// are both instantiated at the conversion, even in an unused default.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 10:45 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 11:29 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 14:33 error "no viable conversion"
struct P;
template<class T> struct Hold {
  constexpr Hold(decltype(nullptr)) { (void)sizeof(T); }
  constexpr ~Hold() { (void)sizeof(T); }
};
void accept(Hold<P> p = nullptr);
struct Holder { Hold<P> value = nullptr; Holder(); ~Holder(); };
