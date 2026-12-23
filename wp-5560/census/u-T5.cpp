using info = decltype(^^int);
namespace n { int f(); template<class T> int ft(); template<class T> constexpr int vt = 1; }
using n::f; using n::ft; using n::vt;
constexpr info f1 = ^^ft<int>;
constexpr info f2 = ^^vt<int>;
