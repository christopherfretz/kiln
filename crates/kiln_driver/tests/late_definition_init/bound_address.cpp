// An address in the array.
extern const int arr[];
extern const int grid[][3];
struct S { int x; int y[2]; };
extern S s[];
extern const int * z;
const int * z = &arr[1];
const int arr[2] = {4, 5};
const int grid[2][3] = {{1, 2, 3}, {4, 5, 6}};
S s[3];
int a;
struct Early { Early() { a = z == &arr[1] ? 5 : 6; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
