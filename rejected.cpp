struct Y { Y() = default; Y(int); };
template <class T, class D> T f(const D &) { return T{}; }
template <class T> int g(T) { Y y{}; return f<T>(Y{y}); }
int main() { return g(0); }
