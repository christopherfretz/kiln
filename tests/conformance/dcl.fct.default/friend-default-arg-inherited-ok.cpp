// A friend that specifies no default argument itself may name a function
// that has one ([dcl.fct.default]/4): the friend of the class template
// inherits it, and the instantiated friend does not specify it either.
struct A {
  int m(int = 3);
  template <class U> int t(U, int = 3);
};
template <class T> struct K1 { friend int A::m(int); };
K1<int> k1;
K1<long> k1l;
template <class T> struct K2 { template <class U> friend int A::t(U, int); };
K2<int> k2;
K2<long> k2l;
int fn(int, int = 2);
template <class T> struct K3 { friend int ::fn(int, int); };
K3<int> k3;
K3<long> k3l;
template <class U> int tf(U, int = 2);
template <class T> struct K4 { template <class U> friend int ::tf(U, int); };
K4<int> k4;
K4<long> k4l;
template <class X> struct B { int m(int = 3); };
template <class T> struct K5 { friend int B<T>::m(int); };
K5<int> k5;
template <class T> struct K6 { friend int tf<>(T, int); };
K6<int> k6;
int unqualified(int, int = 2);
template <class T> struct K7 { friend int unqualified(T, int) { return 1; } };
K7<int> k7;
int use(A a, B<int> b) { return a.m() + a.t(1) + fn(1) + tf(1) + b.m() + unqualified(1); }
