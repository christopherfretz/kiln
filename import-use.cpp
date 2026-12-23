import f;
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d %d %d\n", C<int>::v, C<int *>::v, C<int *>().f(), w<int>, w<int *>); }
