extern "C" int printf(const char*,...); int n; void f(); inline void other() { void f() __attribute__((constructor)); } int main() { printf("%d\n", n); } void f() { n = 50; }
