export module private_adl_fragment;
export namespace n {
struct S { int v; };
int f(S, long) { return 2; }
}
export int local();
module :private;
namespace n {
int f(S, int) { return 1; }
}
template <class T> int inside(T s) { return f(s, 0); }
int local() { return inside(n::S{1}); }
