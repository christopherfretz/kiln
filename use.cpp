int a[by_unavailable];
int b[by_diagnose_if];
int c[by_alignment];
template <int, int, int> struct show;
show<sizeof(a) / sizeof(int), sizeof(b) / sizeof(int), sizeof(c) / sizeof(int)> x;
