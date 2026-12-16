namespace legacy {
struct Base { virtual ~Base(); };
struct Derived : Base {};
template<class T> struct View { int get() const { return 1; } };
template<class T> auto f(T n) -> decltype(static_cast<int>(n)) { return n; }
template<class T> auto dyn(T* n) -> decltype(dynamic_cast<Derived*>(n)) { return dynamic_cast<Derived*>(n); }
template<class T> auto cvt(const T* n) -> decltype(const_cast<T*>(n)) { return const_cast<T*>(n); }
template<class T> auto ptr(T* n) -> decltype(reinterpret_cast<char*>(n)) { return reinterpret_cast<char*>(n); }
template<class T> auto old(T n) -> decltype((int)n) { return n; }
template<class T> auto functional(T n) -> decltype(int(n)) { return n; }
template<class T> auto alloc(T n) -> decltype(new T(n)) { return new T(n); }
template<class T> auto drop(T* n) -> decltype(delete n) { delete n; }
template<class T> int helper(T n) { return n; }
template<class T> auto invoke(T n) -> decltype(::legacy::helper(n)) { return ::legacy::helper(n); }
template<class T> auto member(const View<T>& x) -> decltype(x.get()) { return x.get(); }
template<class T> auto negate(T n) -> decltype(-n) { return -n; }
template<class T> auto sum(T n, T m) -> decltype(n + m) { return n + m; }
template<class T> auto size(T n) -> decltype(sizeof(n)) { return sizeof(n); }
template<class T> auto align(T) -> decltype(alignof(T)) { return alignof(T); }
template<class T> auto fp(T n, T m) -> decltype(m) { return m; }
template<class T> auto number(T n) -> decltype(n + 0.5) { return n + 0.5; }
template<class T> auto text(T n) -> decltype(n + sizeof("xyz")) { return n + sizeof("xyz"); }
template<class T> auto ch(T n) -> decltype(n + 'a') { return n + 'a'; }
template<class T> auto flag(T n) -> decltype(n + true) { return n + true; }
template<class T> auto nil(T* p) -> decltype(p == nullptr) { return p == nullptr; }
template<class T> auto element(T* p) -> decltype(p[0]) { return p[0]; }
}
int g(int n) { return legacy::f(n); }
void exercise(int* p, legacy::Base* b) {
  legacy::dyn(b); legacy::cvt(p); legacy::ptr(p); legacy::old(2); legacy::functional(3);
  legacy::drop(legacy::alloc(4)); legacy::invoke(5); legacy::member(legacy::View<int>{});
  legacy::negate(6); legacy::sum(1,2); legacy::size(7); legacy::align(8); legacy::fp(9,10);
  legacy::number(11); legacy::text(12); legacy::ch(13); legacy::flag(14); legacy::nil(p); legacy::element(p);
}
