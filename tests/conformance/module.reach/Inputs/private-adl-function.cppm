export module private_adl_function;
export namespace n { struct S { int v; }; }
export int local();
module :private;
namespace n { int g(S) { return 1; } }
template <class T> int fn(T s) { return g(s); }
int local() { return fn(n::S{1}); }
