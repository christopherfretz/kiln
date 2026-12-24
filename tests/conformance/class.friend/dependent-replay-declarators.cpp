// [class.friend]: a constructor in the return type of a member function, in a
// conversion operator's type or in a member alias template is no error of the
// class that is not the friend; nor is one in a constraint that is not satisfied.
//@ expect: compile-ok
//@ std: c++20

template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
template <class Z> struct R {
  R() = default;
  template <class T> R(T) requires (sizeof(C(1)) > 0) {}
  decltype(C(1), 1) ret();
  static decltype(C(1), 1) sret();
  auto trail() -> decltype(C(1), 1);
  operator decltype(C(1), 1) *();
  template <class T> using X = decltype(C(1), 1);
  template <class T>
    requires (sizeof(C((int)sizeof(Z))) > 0) || true
  int either(T) { return 1; }
};
static_assert(sizeof(R<int>) == 1 && sizeof(R<long>) == 1);
int r1(R<long> &r) { return r.ret() + r.trail() + R<long>::sret(); }
int *r2(R<long> &r) { return r; }
int r3(R<long> &r) { return r.either(1L); }
R<long>::X<int> x;

// The constraint of a local class's member that has a body.
template <class T> int f(T);
class F {
  F(int) {}
  friend int f<int>(int);
};
template <class T> int f(T) {
  struct L {
    static int g(int) requires (sizeof(F(1)) > 0) { return 1; }
    static int g(...) { return 2; }
  };
  return L::g(1);
}
template int f<int>(int);
template int f<long>(long);
