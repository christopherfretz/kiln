// controls: non-template class; ADL-found operator; dependent member
namespace e { struct E { int v; }; }
inline bool operator==(e::E, e::E) { return true; }
struct N { e::E m; bool operator==(const N&) const = default; };
namespace f { struct F { int v; }; inline bool operator==(F, F) { return true; } }
template <class T> struct L2 { f::F m; bool operator==(const L2&) const = default; };
template <class T> struct L3 { T m; bool operator==(const L3&) const = default; };
int main() { return (N{} == N{}) + (L2<int>{} == L2<int>{}) + (L3<e::E>{} == L3<e::E>{}); }
