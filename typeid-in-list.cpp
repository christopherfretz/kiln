// Valid. Main and clang 22/19 reject; g++ 13/14/16.1 accept (-std=c++20 -fsyntax-only).
#include <typeinfo>
struct B { virtual ~B(); }; struct D : B {};
extern D dd;
template <class T> constexpr int cf() { return 1; }
constexpr const B &g2(int) { return dd; }
template <class V> int f() { return sizeof(char{&typeid(g2(cf<V>())) == &typeid(D) ? 5 : 1000}); }
int r = f<int>();
