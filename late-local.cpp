struct B1 { int m() { return 1; } }; struct B2 { int k() { return 2; } }; namespace N { using B = B1; }
template<class T> int g(T) { struct L; auto f = [](L *p) { return p->N::B::m(); }; struct L : B1, B2 { } l; return f(&l); }
int main() { return g(0); }
