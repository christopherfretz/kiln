namespace lib {
extern "C" struct { int n; } x;
}
namespace app { int g() { return lib::x.n; } }
