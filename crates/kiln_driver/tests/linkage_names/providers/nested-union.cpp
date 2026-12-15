struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy {
struct W { struct { union { NT a; int x; }; }; };
static_assert(!__is_constructible(W, const W&));
int use(W *w) { return w->x; }
}
