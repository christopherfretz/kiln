// A union of flexible array members only has size 0 and is a constant all the same, by itself and as the last
// member of a structure.
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
union U { char c[]; int a[]; };
struct S { int n; U u; };
constexpr U none = {};
constexpr S last = {3, {}};
constinit U elements = {.a = {ice(), 2}};
U started = {.a = {last.n, 2}};
int main() { return elements.a[0] + started.a[0] + last.n; }
