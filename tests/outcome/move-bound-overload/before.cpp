namespace acme {
template<class T> struct V { friend int g(V) { return 1; } };
}
namespace legacy { inline int g(int x) { return x; } }
int use() { return legacy::g(1); }
