namespace legacy { struct NA { NA& operator=(const NA&); int v; };
struct W { struct { union { NA a; int x; }; int y; }; };
int use(W *p) { return p->x + p->y; } }
