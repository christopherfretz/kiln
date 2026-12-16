namespace legacy { struct NT { NT(); NT(const NT&); int v; };
struct W { struct { union { NT a; int x; }; int y; }; };
int use(W *p) { return p->x + p->y; } }
