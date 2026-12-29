using size_t = decltype(sizeof(0));
struct Pool {};
void* operator new(size_t, Pool&, int);
void* operator new(size_t, Pool&, long);
void operator delete(void*, Pool&, int);
void operator delete(void*, Pool&, long);
struct Node { int v; ~Node(); void operator delete(void*); };
int* placed(Pool& p) { return new (p, 1L) int(2); }
int* array(int n) { return new int[n](); }
int* init() { return new int(3); }
void drop(Node* n) { ::delete n; }
void global(int* p) { delete[] p; }
