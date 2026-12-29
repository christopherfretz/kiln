namespace base {
struct Str { const char* p; unsigned n; };
bool operator<(Str a, Str b);
}
namespace util {
struct None {};
template<class T> struct Opt { T v; bool has; };
template<class T, class U> bool operator<(const Opt<T>&, const Opt<U>&);
template<class T> bool operator<(const Opt<T>&, None);
template<class T> bool operator<(None, const Opt<T>&);
template<class T, class U> bool operator<(const Opt<T>&, const U&);
template<class T, class U> bool operator<(const U&, const Opt<T>&);
}
namespace base {
inline bool less(Str a, Str b) { return a < b; }
}
bool use(base::Str a, base::Str b) { return base::less(a, b); }
