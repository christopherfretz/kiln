// [temp.over.link]/6: every place a template-head, a declarator or a
// placeholder can give a concept a constant argument, declared and then
// defined: one template each. clang 19 and 22 and GCC 13 and 16 agree
// (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, int... N> concept P = sizeof(T) >= (0 + ... + N);
template <class T, class U, U N> concept D = sizeof(T) >= N;

template <S<1> T> int f1(T);
template <S<1> T> int f1(T) { return 1; }
template <class T> requires S<T, 1> int f2(T);
template <class T> requires S<T, 1> int f2(T) { return 2; }
template <class T> int f3(T) requires S<T, 1>;
template <class T> int f3(T) requires S<T, 1> { return 3; }
int f4(S<1> auto);
int f4(S<1> auto) { return 4; }
template <class T> S<1> auto f5(T);
template <class T> S<1> auto f5(T) { return 5; }
template <S<1> auto V> int f6();
template <S<1> auto V> int f6() { return 6; }

template <S<1> T> struct G {
  int m();
  template <S<2> U> int n(U);
};
template <S<1> T> int G<T>::m() { return 7; }
template <S<1> T> template <S<2> U> int G<T>::n(U) { return 8; }

template <S<1> T> struct R;
template <S<1> T> struct R { int v = 9; };

template <class T, class U> struct Q;
template <S<1> T> struct Q<T, int>;
template <S<1> T> struct Q<T, int> { int v = 10; };

// The friend reads a private member, so it must be the same template.
class H {
  int v = 11;
  template <S<1> T> friend int f7(T, H);
};
template <S<1> T> int f7(T, H h) { return h.v; }

// A pack of constants, a conjunction, and a parameter whose type is an
// argument before it.
template <P<1, 2> T> int f8(T);
template <P<1, 2> T> int f8(T) { return 12; }
template <class T> requires (S<T, 1> && S<T, 2>) || S<T, 4> int f9(T);
template <class T> requires (S<T, 1> && S<T, 2>) || S<T, 4> int f9(T) { return 13; }
template <class T> requires D<T, T, 1> int f10(T);
template <class T> requires D<T, T, 1> int f10(T) { return 14; }

extern "C" int printf(const char *, ...);
int main() {
  G<int> g;
  printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d\n", f1(0), f2(0), f3(0), f4(0), f5(0), f6<1>(),
         g.m(), g.n(0), R<int>().v, Q<int, int>().v, f7(0, H()), f8(0), f9(0), f10(0));
}
