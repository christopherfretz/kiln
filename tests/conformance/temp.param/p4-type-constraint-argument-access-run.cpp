// [class.access.general]/6: the names and conversions of a member
// template's head are checked with the member's access, also in the head of
// its definition outside the class, before the declarator says which member
// it is: the constant of a type-constraint is converted there by a private
// function. So is it in a friend's. clang 19 and 22 agree (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 7 8 9
template <class T, int N> concept S = sizeof(T) >= N;
struct Host;
template <class T> struct Templ;
class Q {
  friend struct Host;
  template <class T> friend struct Templ;
  constexpr operator int() const { return 1; }
public:
  constexpr Q() {}
};

struct Host {
  template <S<Q{}> T> int member(T);
  template <S<Q{}> T> static int fixed(T);
  template <S<Q{}> T> Host(T, int);
  Host() {}
  int abbreviated(S<Q{}> auto);
  template <S<Q{}> auto V> int value();
  template <S<Q{}> T> struct Class;
  struct Nested {
    template <S<Q{}> T> int member(T);
  };
  template <class T> requires S<T, Q{}> int clause(T);
  int v = 0;
};
template <S<Q{}> T> int Host::member(T) { return 1; }
template <S<Q{}> T> int Host::fixed(T) { return 2; }
template <S<Q{}> T> Host::Host(T, int n) : v(n) {}
int Host::abbreviated(S<Q{}> auto) { return 4; }
template <S<Q{}> auto V> int Host::value() { return 5; }
template <S<Q{}> T> struct Host::Class { int v = 6; };
template <S<Q{}> T> int Host::Nested::member(T) { return 7; }
template <class T> requires S<T, Q{}> int Host::clause(T) { return 8; }

template <class T> struct Templ {
  template <S<Q{}> U> int member(U);
};
template <class T> template <S<Q{}> U> int Templ<T>::member(U) { return 9; }

extern "C" int printf(const char *, ...);
int main() {
  Host h;
  printf("%d %d %d %d %d %d %d %d %d\n", h.member(0), Host::fixed(0), Host(0, 3).v,
         h.abbreviated(0), h.value<1>(), Host::Class<int>().v, Host::Nested().member(0),
         h.clause(0), Templ<int>().member(0));
}
