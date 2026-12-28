export module private_adl_default;
export constexpr int seed = 1;
export namespace n {
struct S { int v; };
int f(S, int, int);
int f(S, long);
int only(S, int, int);
}
module :private;
namespace n {
int f(S, int, int b = 5) { return b; }
int f(S, long) { return 2; }
int only(S, int, int b = 5) { return b; }
}
