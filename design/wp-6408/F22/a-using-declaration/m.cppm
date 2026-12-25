export module m;
export namespace n {
struct E {};
struct Any { template <class T> Any(T &) {} };
int g(Any) { return 1; }
}
export namespace o { int g(n::E &) { return 5; } }
template <class T> int f(T &t) { return g(t); }
export inline int in() { n::E e; return f(e); }
