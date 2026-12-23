int n = 0; int next() { return ++n; }
template<class T> struct X { static const int m; };
template<class T> const int X<T>::m = next();
template<class T, int = sizeof(X<T>::m)> int hit(int) { return 0; }
int r = hit<int>(0);
int a = next();
int q = X<long>::m;
int main() { return a * 100 + X<long>::m * 10 + X<int>::m; }
