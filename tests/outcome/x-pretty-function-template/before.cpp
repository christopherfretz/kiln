void log(const char*);
namespace old {
template <class T> int show(T v) { log(__PRETTY_FUNCTION__); return v; }
template <class T> int name(T v) { log(__func__); return v; }
}
int use() { return old::show(1) + old::name(2); }
