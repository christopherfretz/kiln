// [temp.param]/4, [class.access.general]/6: one error for a bad constant in
// a type-constraint where the template's constraint is compared with
// another declaration's too: the definition of a member outside its class
// (converted with that class's access) and a friend. clang 19 and 22 reject
// both and repeat an error, clang 22 only the first's (WP-6030).
//@ expect: compile-fail
//@ skip(clang): clang 19 and 22 repeat an error for the same argument
//@ std: c++20
//@ strict-diags
//@ diag: 26:13 error "'operator int' is a private member of 'Q'"
//@ diag: 18:13 note "implicitly declared private here"
//@ diag: 30:15 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, char N> concept C = sizeof(T) >= N;
struct Host;
class Q {
  friend struct Host;
  constexpr operator int() const { return 1; }
public:
  constexpr Q() {}
};

struct Outside {
  template <S<1> T> int member(T);
};
template <S<Q{}> T> int Outside::member(T) { return 1; }

struct Friend {
  template <S<1> T> friend int good(T);
  template <C<300> T> friend void befriended(T);
};
