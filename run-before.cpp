extern "C" int puts(const char *);
void f();
void u() { __attribute__((constructor)) void f(); }
void f() { puts("f"); }
int main() { puts("main"); }
