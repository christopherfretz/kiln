namespace legacy {
namespace in {
template <class T> int k(T) { return 1; }
inline int k(const char *) { return 2; }
}
template <class T> auto f(T t) -> decltype(in::k(t)) { return in::k(t); }
}
int g() { return legacy::f(1); }
int h() { return 3; }
