namespace lib {
namespace v1 { namespace { int x() { return 1; } } }
namespace v2 { namespace { int x() { return 2; } } }
int g() { return v1::x() + v2::x(); }
}
