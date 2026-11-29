// [temp.expl.spec]/1, [class.friend]/7: a friend declaration naming a member
// function of a class template specialization does not replace the member in
// the specialization's lookup table or alter its redeclaration chain; a later
// explicit specialization (or declaration followed by definition) still matches
// the member, is called, and receives the granted friendship.
//@ expect: run
//@ strict-diags
//@ std: c++20
//@ exit: 0

namespace n {
template <class T> struct S {
  int f() { return 100; }
  int h() { return 300; }
  int h(int x) { return 400 + x; }
  template <class U> int g(U) { return 200; }
};
} // namespace n

// 1. Direct repro: friend before explicit specialization, with access check.
struct G {
private:
  static constexpr int secret = 1;
  friend int n::S<int>::f();
  friend int n::S<int>::h();
  friend int n::S<int>::g<>(int);
  friend int n::S<long>::g(int);
};
template <> int n::S<int>::f() { return G::secret; }

// 2. Friend declared after explicit specialization declaration, before def.
template <> int n::S<long>::f();
struct G2 {
private:
  static constexpr int secret = 2;
  friend int n::S<long>::f();
};
template <> int n::S<long>::f() { return G2::secret; }

// 3. Friend declared after explicit specialization definition.
template <> int n::S<short>::f() { return 3; }
struct G3 {
  friend int n::S<short>::f();
};

// 4. Friend in a class template: instantiated before, after, and dependent.
template <class U> struct GT1 {
private:
  static constexpr int secret = 4;
  friend int n::S<char>::f();
};
GT1<int> gt1;
template <> int n::S<char>::f() { return GT1<int>::secret; }

template <class U> struct GT2 {
private:
  static constexpr int secret = 5;
  friend int n::S<unsigned>::f();
};
template <> int n::S<unsigned>::f() { return GT2<int>::secret; }
GT2<int> gt2;

template <class U> struct GT3 {
private:
  static constexpr int secret = 6;
  friend int n::S<U>::f();
};
GT3<signed char> gt3;
template <> int n::S<signed char>::f() { return GT3<signed char>::secret; }

// 5. Member function template specializations after template-id and deduced friends.
template <> template <> int n::S<int>::g(int) { return G::secret + 10; }
template <> template <> int n::S<long>::g(int) { return G::secret + 20; }

// 6. Overloaded member: friend names h(), explicit specs define h(int) and h().
template <> int n::S<int>::h(int x) { return x + 7; }
template <> int n::S<int>::h() { return G::secret + 30; }

// 7. Explicit specialization declared first, then defined later, after friend.
struct G4 {
private:
  static constexpr int secret = 9;
  friend int n::S<unsigned long>::f();
};
template <> int n::S<unsigned long>::f();
template <> int n::S<unsigned long>::f() { return G4::secret; }

// 8. Friend without explicit specialization: ordinary call still calls primary.
struct G5 {
  friend int n::S<double>::f();
};

int main() {
  if (n::S<int>().f() != 1)
    return 1;
  if (n::S<long>().f() != 2)
    return 2;
  if (n::S<short>().f() != 3)
    return 3;
  if (n::S<char>().f() != 4)
    return 4;
  if (n::S<unsigned>().f() != 5)
    return 5;
  if (n::S<signed char>().f() != 6)
    return 6;
  if (n::S<int>().g(0) != 11)
    return 7;
  if (n::S<long>().g(0) != 21)
    return 8;
  if (n::S<int>().h(5) != 12)
    return 9;
  if (n::S<int>().h() != 31)
    return 10;
  if (n::S<unsigned long>().f() != 9)
    return 11;
  if (n::S<double>().f() != 100)
    return 12;
  if (n::S<int>().g(0.0) != 200)
    return 13;
  return 0;
}
