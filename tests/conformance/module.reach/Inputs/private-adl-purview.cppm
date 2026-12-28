export module private_adl_purview;
export namespace n {
struct S { int v; };
int f(S, long) { return 2; }
}
export template <class T> inline int pvt = f(T{}, 0);
export int local();
module :private;
namespace n { int f(S, int) { return 1; } }
int local() { return pvt<n::S>; }
