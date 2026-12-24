// [temp.inst]/4, [basic.def.odr]/8 (WP-5878): the instantiation of a
// template that names a static data member of a specialization uses it:
// the member is defined and started, once, in the order of the uses. One
// used directly later (`again`) is defined with the body that uses it
// first (clang queues a variable at each use; g++ has its own order).
//@ expect: run
//@ std: c++17
//@ skip(gcc): g++ starts them in its own order
extern "C" int printf(const char *, ...);
int order[64], count;
int start(int n) {
  order[count++] = n;
  return 0;
}
template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);
template <int N> int vt = start(N);
template <int *P> int deref() { return *P; }

template <class T> int body() { return X<1>::m; }
template <class T> struct C {
  int member() { return X<2>::m; }
  int init = X<3>::m;
};
template <class T> struct S { static int s; };
template <class T> int S<T>::s = X<4>::m;
auto generic = [](auto) { return X<5>::m; };
template <class T> int default_arg(T, int i = X<6>::m) { return i; }
template <class T> int *address() { return &X<7>::m; }
template <class T> int object(X<8> *x) { return x->m; }
template <class T> int branch() {
  if constexpr (sizeof(T) == sizeof(int)) return X<9>::m;
  return 0;
}
template <class T> int local() {
  struct L {
    int f() { return [] { return X<10>::m; }(); }
  };
  return L().f();
}
template <class T> int variable() { return vt<11>; }
template <class T> constexpr int maybe(bool b) { return b ? 0 : X<12>::m; }
template <class T> int dependent() { return X<sizeof(T) + 9>::m; }
template <class T> int targ() { return deref<&X<14>::m>(); }
template <class T> int explicit_inst() { return X<15>::m; }

int f1() { return body<int>(); }
int f2() { return C<int>{}.member(); }
int f4() { return S<int>::s; }
int f5() { return generic(1); }
int f6() { return default_arg(1); }
int f7() { return *address<int>(); }
int f8() { return object<int>(nullptr); }
int f9() { return branch<int>(); }
int f10() { return local<int>(); }
int f11() { return variable<int>(); }
constexpr int f12 = maybe<int>(true);
int f13() { return dependent<int>(); }
int f14() { return targ<int>(); }
template int explicit_inst<int>();
int again() { return X<1>::m + body<long>(); }

constexpr int expected[] = {1, 3, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15};

int main() {
  int bad = count != sizeof(expected) / sizeof(int);
  for (int i = 0; i < count; ++i) {
    bad |= i >= 15 || order[i] != expected[i];
    printf("%d ", order[i]);
  }
  printf("\n");
  return bad + again() + f1() + f2() + f4() + f5() + f6() + f7() + f8() + f9() + f10() + f11() +
         f12 + f13() + f14();
}
