// [temp.inst]/5: the destructor is instantiated at the conversion,
// even when a later call uses the default argument.
//@ expect: compile-fail
//@ std: c++20
// The error points back to the written default.
//@ strict-diags
//@ diag: 13:29 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 15:25 note "in instantiation of member function 'Hold<P>::~Hold' requested here"
//@ diag: 10:8 note "forward declaration of 'P'"
struct P;
template<class T> struct Hold {
  constexpr Hold(decltype(nullptr)) {}
  constexpr ~Hold() { (void)sizeof(T); }
};
void accept(Hold<P> p = nullptr);
void use() { accept(); }
