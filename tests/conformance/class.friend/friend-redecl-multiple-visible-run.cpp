// [namespace.memdef]/3, [class.friend]/7: multiple friend declarations
// redeclaring an already-visible function, class template, or function
// template leave the visible lookup entry intact so a subsequent out-of-line
// definition replaces it cleanly without duplicating entries in lookup.
//@ expect: run
//@ strict-diags
//@ std: c++20
//@ exit: 0

namespace N {
int f();
template <class T> struct X;
template <class T> int tf(T);

struct G1 {
private:
  static constexpr int a = 10;
  friend int f();
  template <class T> friend struct X;
  template <class T> friend int tf(T);
};

struct G2 {
private:
  static constexpr int b = 20;
  friend int f();
  template <class T> friend struct X;
  template <class T> friend int tf(T);
};

int f() { return G1::a + G2::b; }
template <class T> struct X {
  int v() const { return G1::a + G2::b + static_cast<int>(sizeof(T)); }
};
template <class T> int tf(T x) { return G1::a + G2::b + static_cast<int>(x); }
} // namespace N

int main() {
  if (N::f() != 30)
    return 1;
  if (N::X<int>().v() != 30 + static_cast<int>(sizeof(int)))
    return 2;
  if (N::tf(5) != 35)
    return 3;
  return 0;
}
