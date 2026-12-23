struct I; namespace n { struct M { int a[2]; }; int* begin(M&); int* end(M&); template <class T> I begin(T&) { throw 0; } template <class T> I end(T&, int = 0) { throw 0; } }
void g(n::M m) { for (int x : m) ; }
