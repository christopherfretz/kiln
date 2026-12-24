template<class T> __attribute__((section("S"))) int v = 1;
int *p = &v<int>;
