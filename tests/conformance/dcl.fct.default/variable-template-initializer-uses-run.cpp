//@ expect: run
//@ std: c++20
// WP-5656: what the initializer of a variable instantiated in a default
// argument uses is used by the variable, not by the argument: `mk<int>` is
// instantiated although no call uses the argument (it was undefined at link time).
int runs;
template<class T> int &mk() { ++runs; static int i = 7; return i; }
template<class T> int &vr = mk<T>();
template<class T> struct A { static int &r; };
template<class T> int &A<T>::r = mk<T>();
bool f(const void *p = &vr<int>, const void *q = &A<long>::r) { return p == q; }
int main() { return runs - 2; }
