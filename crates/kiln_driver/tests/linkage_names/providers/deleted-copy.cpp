struct NT { NT(){} NT(const NT&)=delete; NT(NT&&)=delete; ~NT(){} int v; };
namespace legacy {
struct W { struct { NT a; int x; }; };
int use(W *w) { return w->x; }
}
