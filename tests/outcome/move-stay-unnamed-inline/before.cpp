namespace lib {
inline namespace v {
namespace {
int a() { return 1; }
int b() { return a(); }
}
}
int g() { return b(); }
}
