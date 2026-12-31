#include <typeinfo>
namespace lib { extern "C" struct { int n; } x; }
const char *f() { return typeid(lib::x).name(); }
