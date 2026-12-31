#include <typeinfo>
namespace app { extern "C" struct { int n; } x; }
const char *f() { return typeid(app::x).name(); }
