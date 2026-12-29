namespace acme {
static union { int i; float g; };
inline int f() { return 1; }
}
int use() { return acme::i + acme::f(); }
