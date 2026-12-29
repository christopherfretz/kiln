template<class T> struct V { V(T t) : t(t) {} virtual ~V() {} T t; };
template<class T> V<T>* mk(T t) { return new V<T>(t); }
void g(void* x = mk([a = 1] { return a; })) {}
void f() { g(); }
