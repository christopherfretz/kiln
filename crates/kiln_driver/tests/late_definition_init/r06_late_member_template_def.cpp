template<class T> struct S{ static const int a; };
int v = S<int>::a;
template<class T> const int S<T>::a = 9;
int main() { return v; }
