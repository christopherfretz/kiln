namespace acme {
namespace in {
template <class T> int k(T) { return 1; }
}
}
namespace legacy {
namespace in {
using acme::in::k;
inline int k(const char *) { return 2; }
}
}
namespace acme {
template <class T> auto f(T t) -> decltype(legacy::in::k(t)) { return legacy::in::k(t); }
}
int g() { return acme::f(1); }
int h() { return 3; }
