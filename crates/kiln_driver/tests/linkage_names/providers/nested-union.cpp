struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy {
struct W { struct { union { NT a; int x; }; }; };
int use(W *w) { return w->x; }
}
