// [temp.inst]/5: the call uses the argument. Report the missing
// definition at the call even though conversion took place earlier.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang 19 and 22 diagnose at the default argument
//@ strict-diags
//@ diag: 13:29 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 16:14 note "in instantiation of member function 'Hold<P>::~Hold' requested here"
//@ diag: 10:8 note "forward declaration of 'P'"
struct P;
template<class T> struct Hold {
  constexpr Hold(decltype(nullptr)) {}
  constexpr ~Hold() { (void)sizeof(T); }
};
void accept(Hold<P> p = nullptr);
void use() { accept(); }
