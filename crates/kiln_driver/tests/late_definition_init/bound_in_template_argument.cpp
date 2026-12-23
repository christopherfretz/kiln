// __builtin_constant_p of a difference in an array of unknown bound, inside a template argument.
extern const int arr[];
template <bool B> struct Pick { static constexpr int v = B ? 5 : 6; };
int z = Pick<__builtin_constant_p(&arr[1] - arr)>::v;
const int arr[2] = {4, 5};
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
