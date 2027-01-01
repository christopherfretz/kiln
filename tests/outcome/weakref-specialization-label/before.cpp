template<class T> int v = 1;
template<> int v<int> asm("T") = 2;
static int w __attribute__((weakref("T")));
int use() { return &w ? w : 7; }
