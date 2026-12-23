#define ID(c) c
int a[ID(1 * __builtin_COLUMN())];
static_assert(sizeof(a) / sizeof(int) == 32);
