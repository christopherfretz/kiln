// Constants that cannot change the value of a variable give it no mark: that of
// a variable whose value nobody asks for, that of a function's body where the
// trait asks for its exception specification, and the completeness of a
// parameter's class in a function that the trait does not choose among.
constexpr int f();
struct Z;
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <class T> constexpr int w = LATE(T);
template <class T> struct Unused {
  enum { v = 3 };
  typedef decltype(w<T>) U;
};
template <class T> struct Const {
  static const int k = LATE(T);
  enum { v = 3 };
};
template <class T> struct Constexpr {
  static constexpr int k = LATE(T);
  enum { v = 3 };
};
template <class T> struct Local {
  template <class U> static auto g(U) {
    static const int k = LATE(U);
    return 1L;
  }
  typedef decltype(g(T())) Result;
  enum { v = 3 };
};
struct Body {
  template <class U> Body(U) noexcept {
    enum { k = LATE(U) };
  }
};
struct Named {
  Named(int);
  void g(Z);
};
template <class T> struct X {
  static int variable, const_member, constexpr_member, local, body, member;
};
template <class T> int X<T>::variable = Unused<T>::v;
template <class T> int X<T>::const_member = Const<T>::v;
template <class T> int X<T>::constexpr_member = Constexpr<T>::v;
template <class T> int X<T>::local = Local<T>::v;
template <class T> int X<T>::body = __is_nothrow_constructible(Body, T);
template <class T> int X<T>::member = __is_constructible(Named, T);
int r = X<int>::variable + X<int>::const_member + X<int>::constexpr_member + X<int>::local + X<int>::body +
        X<int>::member;
constexpr int f() { return 7; }
struct Z {
  Z(int);
};
Body body(1);
int main() { return r; }
