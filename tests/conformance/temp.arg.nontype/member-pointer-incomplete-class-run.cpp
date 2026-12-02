// [dcl.mptr]/1, [temp.param]/7, [temp.inst]/2: forming a pointer-to-member
// type or declaring a non-type template parameter of pointer-to-member type
// does not require the class to be complete and does not implicitly
// instantiate a class template specialization (WP-3931). Found by a tooling
// client.
//@ expect: run
//@ std: c++23
//@ stdout: 42 50 42 42 42 99 7 11
#include <cstdio>

template <class> struct E;
template <int E<int>::*> int m();
template <void (E<int>::*)()> int mf();
template <class T, int E<T>::*> int mt();

using A = E<int>;
template <int A::*> int ma();
E<int> make_e();
template <int decltype(make_e())::*> int md();

struct Inc;
template <int Inc::*> int mn();

// Forming `int Bad<int>::*` must not instantiate `Bad<int>`.
template <class T> struct Bad {
  typename T::nope x;
};
template <int Bad<int>::*> int mb() { return 7; }

// Dependent member-pointer NTTP instantiated with an incomplete class.
template <class T> struct NeverDef;
template <class T, int NeverDef<T>::*> int m_never() { return 11; }

template <class T> struct E {
  T x;
  int y;
  void g() { y += x; }
};

struct Inc {
  int x;
};

template <int E<int>::*P> int m() {
  E<int> e{42, 0};
  return e.*P;
}

template <void (E<int>::*P)()> int mf() {
  E<int> e{42, 8};
  (e.*P)();
  return e.y;
}

template <class T, int E<T>::*P> int mt() {
  E<T> e{42, 0};
  return e.*P;
}

template <int A::*P> int ma() {
  E<int> e{42, 0};
  return e.*P;
}

template <int decltype(make_e())::*P> int md() {
  E<int> e{42, 0};
  return e.*P;
}

template <int Inc::*P> int mn() {
  Inc i{99};
  return i.*P;
}

int main() {
  std::printf("%d %d %d %d %d %d %d %d\n",
              m<&E<int>::x>(),
              mf<&E<int>::g>(),
              mt<int, &E<int>::x>(),
              ma<&E<int>::x>(),
              md<&E<int>::x>(),
              mn<&Inc::x>(),
              mb<nullptr>(),
              m_never<int, nullptr>());
}
