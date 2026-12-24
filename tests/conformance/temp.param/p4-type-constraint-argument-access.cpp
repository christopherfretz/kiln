// [class.access.general]/6: the conversion function of a type-constraint's
// constant is checked with the access of the declaration that writes it: a
// declaration without that access gets one error. clang 19 and 22 agree
// (WP-6030).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 27:13 error "'operator int' is a private member of 'Q'"
//@ diag: 22:13 note "implicitly declared private here"
//@ diag: 28:19 error "'operator int' is a private member of 'Q'"
//@ diag: 22:13 note "implicitly declared private here"
//@ diag: 29:13 error "'operator int' is a private member of 'Q'"
//@ diag: 22:13 note "implicitly declared private here"
//@ diag: 30:13 error "'operator int' is a private member of 'Q'"
//@ diag: 22:13 note "implicitly declared private here"
//@ diag: 32:15 error "'operator int' is a private member of 'Q'"
//@ diag: 22:13 note "implicitly declared private here"
template <class T, int N> concept S = sizeof(T) >= N;
struct Host;
class Q {
  friend struct Host;
  constexpr operator int() const { return 1; }
public:
  constexpr Q() {}
};

template <S<Q{}> T> int free(T);
int abbreviated(S<Q{}> auto);
template <S<Q{}> auto V> int value();
template <S<Q{}> T> struct Class {};
struct Other {
  template <S<Q{}> T> int member(T);
};
