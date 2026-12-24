template<class T> __attribute__((weak)) int v = 1;
int *use() { return &v<int>; }
