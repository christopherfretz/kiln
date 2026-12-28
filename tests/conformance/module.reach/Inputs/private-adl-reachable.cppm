export module private_adl_reachable;
export namespace n {
struct S {};
int visible(S) { return 3; }
}
namespace n {
int reachable(S) { return 4; }
}
