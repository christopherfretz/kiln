namespace lib {
inline namespace v {
namespace {
int a() { return 1; }
}
}
}
namespace app {
inline namespace v {
namespace {
int b() { return lib::a(); }
}
}
int g() { return b(); }
}
