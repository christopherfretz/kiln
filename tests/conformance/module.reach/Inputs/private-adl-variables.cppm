export module private_adl_variables;
export namespace n {
struct S { int v; };
int f(S, long) { return 2; }
}
export int local(int);
module :private;
namespace n { int f(S, int) { return 1; } }
template <class T> int vt = f(T{}, 0);
template <class T> struct M { static inline int sm = f(T{}, 0); };
int local(int i) { return i ? vt<n::S> : M<n::S>::sm; }
