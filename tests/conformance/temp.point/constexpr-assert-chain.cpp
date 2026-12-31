// [temp.point]/7: keep the full request chain when the check waits.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 11:17 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 16:27 note "in instantiation of function template specialization 'bad<P>' requested here"
//@ diag: 18:24 note "in instantiation of member function 'U<P>::~U' requested here"
//@ diag: 9:8 note "forward declaration of 'P'"
struct P;
template<class T> constexpr void bad(T* p) {
  static_assert(sizeof(T) > 0);
  delete p;
}
template<class T> struct U {
  T* p = nullptr;
  constexpr ~U() { if (p) bad<T>(p); }
};
struct Owner { U<P> u; Owner() {} };
