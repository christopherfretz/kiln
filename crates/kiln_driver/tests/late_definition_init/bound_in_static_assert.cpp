// __builtin_constant_p of a difference in an array of unknown bound, inside a static_assert.
extern const int arr[];
static_assert(__builtin_constant_p(&arr[1] - arr));
int z = 5;
const int arr[2] = {4, 5};
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
