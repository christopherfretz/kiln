namespace app { namespace { inline int helper() { return 0; } } inline int u0() { return helper(); } }
namespace old { inline int f() { return 1; } }
int use() { return old::f() + app::u0(); }
