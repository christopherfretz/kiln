namespace lib {
namespace v1 { namespace { int x() { return 1; } } }
}
namespace app {
namespace v2 { namespace { int x() { return 2; } } }
int g() { return lib::v1::x() + v2::x(); }
}
