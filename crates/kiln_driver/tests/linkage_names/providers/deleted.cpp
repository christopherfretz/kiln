namespace legacy {
struct NT { NT(); NT(const NT&); ~NT(); int v; };
union U { NT a; int x; };
struct W { union { NT a; int x; }; };
static_assert(!__is_constructible(U, const U&));
static_assert(!__is_constructible(W, const W&));
int use(U *u, W *w) { return u->x + w->x; }
}
