// [basic.start.dynamic]/1, [temp.inst]/4: `X<int>::m`, named only in the
// `sizeof` of a default template argument, is not defined there: the
// definition's point of instantiation is its odr-use in `main`, after
// `X<long>::m` and `a`, so it is initialized last. Reduced from real code
// (WP-5599).
//@ expect: run
//@ std: c++17
//@ exit: 56
int n = 0;
int next() { return ++n; }
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = next();
template <class T, int = sizeof(X<T>::m)> int hit(int) { return 0; }
int r = hit<int>(0);
int a = next();
int q = X<long>::m;
int main() { return a * 100 + X<long>::m * 10 + X<int>::m; }
