namespace lib {
namespace {
namespace {
int a() { return 1; }
}
}
}
namespace app {
namespace {
namespace {
int b() { return lib::a(); }
}
}
int g() { return b(); }
}
