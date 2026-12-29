namespace app { namespace { inline int helper() { return 0; } } inline int u0() { return helper(); } }
namespace app { inline int f() { return 1; } }
int use() { return app::f() + app::u0(); }
