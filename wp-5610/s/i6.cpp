struct M { int v; };
struct I;
template <class T> I operator==(const T&, I);
template <class T> I operator==(I, const T&) { return {}; }
bool f(M a) { return a == 1; }
bool g(M a) { return 1 != a; }
