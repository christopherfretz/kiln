// __builtin_constant_p of a difference in an array of unknown bound, inside an array bound.
extern const int arr[];
char c[__builtin_constant_p(&arr[1] - arr) ? 5 : 6];
int z = sizeof c;
const int arr[2] = {4, 5};
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
