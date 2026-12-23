#include <typeinfo>
#include <cstdio>
struct P { virtual ~P() {} int m; };
int main() { P q; auto l = [=] { std::printf("%d %s\n", typeid(q) == typeid(P), typeid(q).name()); }; l(); [q]{ std::printf("%d\n", typeid(q) == typeid(P)); }(); }
