namespace legacy {
struct NT { NT(); NT(const NT&); ~NT(); int v; };
union U { NT a; int x; };
struct W { union { NT a; int x; }; };
int use(U *u, W *w) { return u->x + w->x; }
}
