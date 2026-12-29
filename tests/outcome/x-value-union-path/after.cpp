union Word { int i; int j; int k; };
extern Word w;
consteval const int* at() { return &w.k; }
const int* use() { return at(); }
