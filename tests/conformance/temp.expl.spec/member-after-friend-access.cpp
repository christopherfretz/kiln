// [temp.expl.spec]/1, [class.friend]/7: private-member access controls for
// explicit specializations after a friend declaration names a member of a
// class template specialization. Only the befriended overload and
// specialization receive access.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 31:47 error "'secret' is a private member of 'G'"
//@ diag: 25:24 note "declared private here"
//@ diag: 32:47 error "'secret' is a private member of 'G'"
//@ diag: 25:24 note "declared private here"
//@ diag: 33:62 error "'secret' is a private member of 'G'"
//@ diag: 25:24 note "declared private here"

namespace n {
template <class T> struct S {
  int f();
  int f(int);
  template <class U> int g(U);
};
} // namespace n

struct G {
private:
  static constexpr int secret = 42;
  friend int n::S<int>::f();
  friend int n::S<int>::g<>(int);
};

template <> int n::S<int>::f() { return G::secret; }
template <> int n::S<int>::f(int) { return G::secret; }
template <> int n::S<double>::f() { return G::secret; }
template <> template <> int n::S<int>::g(double) { return G::secret; }
