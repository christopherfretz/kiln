module;
// only the global module fragment has namespace s::r::d
namespace s { namespace r { namespace d { inline int z() { return 1; } } inline int f() { return d::z(); } } }
export module M;
export int m() { return s::r::f(); }
