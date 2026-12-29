union Word { int i; unsigned u; };
struct Pair { int a; int b; };
struct Item { Item(int = 7); int v; };
struct Other { int v; };
int active() { Word w{.i = 1}; return sizeof(w); }
int filled() { Item a[3]{1}; return a[1].v; }
int paren() { Pair p(1, 2); return p.a; }
int designated() { Pair p{.a = 1}; return p.b; }
int same() { Pair p{1, 2}; int a[4] = {1}; return p.a + a[2]; }
