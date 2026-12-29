namespace acme {
template<class T> struct V { friend int g(V) { return 1; } };
}
namespace acme { inline int g(int x) { return x; } }
int use() { return acme::g(1); }
