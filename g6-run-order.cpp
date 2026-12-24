extern "C" int puts(const char *);
template<class T> void f() { puts("200"); }
template __attribute__((constructor(200))) void f<int>();
__attribute__((constructor(150))) void g() { puts("150"); }
int main() {}
