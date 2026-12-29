extern int a[4];
consteval const int* at() { return &a[2]; }
const int* use() { return at(); }
