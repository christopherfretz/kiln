#include <typeinfo>
#include <cstdio>
struct P { virtual ~P() {} int id = 1; }; P mk() { std::puts("mk"); P p; p.id = 7; return p; }
template<class T> P vo = mk();
int main() { bool b = typeid(vo<int>) == typeid(P); std::printf("%d %d\n", b, vo<int>.id); }
