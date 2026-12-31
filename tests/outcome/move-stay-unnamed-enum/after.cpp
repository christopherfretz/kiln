namespace lib {
namespace {
enum E { value = 3 };
}
}
namespace app {
namespace {
int b() { return lib::value; }
}
int g() { return b(); }
}
