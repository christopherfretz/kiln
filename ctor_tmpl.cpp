extern "C" int printf(const char*,...); int n; void f(); template<class T> void never() { void f() __attribute__((constructor)); } int main() { printf("%d\n", n); } void f() { n = 50; }
