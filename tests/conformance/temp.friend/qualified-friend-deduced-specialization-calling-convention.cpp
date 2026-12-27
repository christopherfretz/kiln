// [temp.friend]/1.2 (WP-5992): a qualified friend function declaration that
// matches a specialization by deduction has its calling convention, in a
// class and in a class template. The target is pinned: `ms_abi` is x86-64's.
//@ expect: compile-fail
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
//@ diag: 14:46 error "function declared 'ms_abi' here was previously declared without calling convention"
//@ diag: 18:46 error "function declared 'ms_abi' here was previously declared without calling convention"
namespace acme {
template <class T> int f(T &);
template <class T> __attribute__((ms_abi)) int ms(T &);
} // namespace acme
class S {
  friend __attribute__((ms_abi)) int ::acme::f(S &);
  friend __attribute__((ms_abi)) int ::acme::ms(S &);
};
template <class U> class D {
  friend __attribute__((ms_abi)) int ::acme::f(D &);
  friend __attribute__((ms_abi)) int ::acme::ms(D &);
};
template class D<int>;
