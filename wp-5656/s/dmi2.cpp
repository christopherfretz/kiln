int c; template<class T> struct R { R() { ++c; } }; template<class S> struct H { R<S> v{}; int n = 0; };
void f(H<int> o = {}) {}
#ifdef A
int main() { H<int> h = {}; return c == 1 ? 0 : 1; }
#else
int main() { f(); return c == 1 ? 0 : 1; }
#endif
