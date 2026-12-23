using info = decltype(^^int);
namespace a { namespace b { int x(); } } namespace c = a::b; namespace d { namespace e = a::b; }
constexpr info a1 = ^^c, a2 = ^^d::e; int c1 = c::x(), c2 = d::e::x();
namespace g = c; using namespace c;
static_assert(^^c != ^^a::b);
