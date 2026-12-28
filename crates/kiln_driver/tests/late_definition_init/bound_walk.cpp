// A loop from the start to an address in the array.
extern const int arr[];
extern const int grid[][3];
struct S { int x; int y[2]; };
extern S s[];
constexpr int walk(const int *p, const int *e) { int n = 0; for (; p != e; ++p) ++n; return n; }
extern int z;
int z = walk(arr, arr + 2);
const int arr[2] = {4, 5};
const int grid[2][3] = {{1, 2, 3}, {4, 5, 6}};
S s[3];
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
