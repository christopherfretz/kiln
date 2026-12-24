extern "C" int puts(const char *);
template<class T> void a() { puts("200"); }
template<class T> void b() { puts("150"); }
template __attribute__((constructor(200))) void a<int>();
template __attribute__((constructor(150))) void b<int>();
int main() {}
