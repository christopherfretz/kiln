template<class T> struct S{ static const int a; };
template<> const int S<int>::a;
int v = S<int>::a;
template<> const int S<int>::a = 9;
int main() { return v; }
