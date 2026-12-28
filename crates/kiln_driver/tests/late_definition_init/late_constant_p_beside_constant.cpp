extern const int k;
int c = k + (__builtin_constant_p(k) ? 10 : 20);
extern const int k = 7;
int main() { return c; }
