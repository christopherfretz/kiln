union Word { int i; int j; int k; };
extern Word w;
consteval const int* at() { return &w.j; }
const int* use() { return at(); }
