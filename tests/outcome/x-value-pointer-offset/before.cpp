extern int a[4];
consteval const int* at() { return &a[1]; }
const int* use() { return at(); }
