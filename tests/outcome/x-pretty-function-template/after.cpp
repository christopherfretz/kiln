void log(const char*);
namespace application {
template <class T> int show(T v) { log(__PRETTY_FUNCTION__); return v; }
template <class T> int name(T v) { log(__func__); return v; }
}
int use() { return application::show(1) + application::name(2); }
