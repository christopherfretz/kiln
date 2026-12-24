template<class T> __attribute__((section("sec_a"))) int v = 1;
int *use() { return &v<int>; }
