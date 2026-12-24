module;
namespace a { constexpr int v = 1; }
namespace N = a;
export module m6;
export int in_module() { return N::v; }
