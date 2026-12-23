// A rejected candidate of argument-dependent lookup does not complete K<int> here; `z` below does.
// K<int> defines `flag`; `pf` asks whether a call to it is constant, and is decided at its declaration.
// Before WP-5584 `pf` was decided at the end of the unit and both programs returned 50.
struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int touch(...);
namespace lib { int touch(const K<int> &); }
int seven() { return 7; }
int fifty() { return 50; }
namespace other { struct E { int v; }; }
static_assert(sizeof(touch(other::E{})) == 4, "");
int (*const pf)() = __builtin_constant_p(flag(Tag{})) ? fifty : seven;
int z = sizeof(K<int>);
int (*const *address)() = &pf; // so that `pf` is emitted
int main() { return pf(); }
