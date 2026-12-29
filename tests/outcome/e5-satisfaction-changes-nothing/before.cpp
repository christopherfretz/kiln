namespace hashing {
struct Builder { unsigned long h = 0; };
template<class T>
concept HasAddHash = requires(Builder& hb, const T& v) { addHash(hb, v); };
template<class T> unsigned long cost(const T& v, long) requires HasAddHash<T>;
template<class T> unsigned long cost(const T&, int) { return sizeof(T); }
}
namespace geo { template<class T> void addHash(hashing::Builder&, const T&); }
namespace model { struct Point { int x, y; }; }
unsigned long use(const model::Point& p) { return hashing::cost(p, 0); }
