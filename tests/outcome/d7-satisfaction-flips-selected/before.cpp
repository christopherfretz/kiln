namespace hashing {
struct Builder { unsigned long h = 0; };
template<class T>
concept HasAddHash = requires(Builder& hb, const T& v) { addHash(hb, v); };
template<class T> unsigned long hashOf(const T& v) requires HasAddHash<T> {
  Builder hb; addHash(hb, v); return hb.h;
}
template<class T> unsigned long hashOf(const T&) { return sizeof(T); }
}
namespace geo { template<class T> void addHash(hashing::Builder&, const T&) {} }
namespace model { struct Point { int x, y; }; }
unsigned long use(const model::Point& p) { return hashing::hashOf(p); }
bool probe() { return hashing::HasAddHash<model::Point>; }
