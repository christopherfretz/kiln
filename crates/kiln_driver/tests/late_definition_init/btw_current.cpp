// Members of the current instantiation, named without `this`; one is explicitly specialized.
template <class T> struct X { static constexpr int k = 4; static const int q; static int m; static int p; };
template <class T> const int X<T>::q = sizeof(T);
template <class T> int X<T>::m = k + 1;
template <class T> int X<T>::p = q + 1;
template <> const int X<char>::q = 77;
template int X<int>::m;
template int X<int>::p;
template int X<long>::p;
template int X<char>::p;
int main() { return X<int>::m + X<int>::p + X<long>::p + X<char>::p; }
