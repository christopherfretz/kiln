// A difference in an element that is an array itself.
extern const int arr[];
extern const int grid[][3];
struct S { int x; int y[2]; };
extern S s[];
extern int z;
int z = &grid[1][2] - grid[1];
const int arr[2] = {4, 5};
const int grid[2][3] = {{1, 2, 3}, {4, 5, 6}};
S s[3];
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
