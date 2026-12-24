template<class T> __attribute__((visibility("hidden"))) int v = 1;
int *use() { return &v<int>; }
