namespace __attribute__((type_visibility("hidden"))) N {
inline int f() { struct L { virtual int k() { return 1; } } l; L *p = &l; return p->k(); }
}
int g() { return N::f(); }
