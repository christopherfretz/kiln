namespace lib {
struct Id { int v; friend int rank(Id a, long) { return a.v; } };
}
namespace tools { int rank(lib::Id a, int) { return -a.v; } }
namespace app { template<class T> int order(T a) { return rank(a, 0); } }
int use(lib::Id i) { return app::order(i); }
