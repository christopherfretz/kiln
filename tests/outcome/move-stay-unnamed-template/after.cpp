namespace lib {
namespace {
template<class T> int get(T x) { return x; }
}
}
namespace app {
namespace {
int b() { return lib::get(3); }
}
int g() { return b(); }
}
