namespace lib {
namespace {
template<class T> int get(T x) { return x; }
int b() { return get(3); }
}
int g() { return b(); }
}
