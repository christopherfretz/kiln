union Word { int i; int j; };
extern Word w;
consteval const int* at() { return &w.i; }
const int* use() { return at(); }
