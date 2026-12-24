// Two arrays that could be empty could be at one address.
extern const int arr[];
extern const int grid[][3];
struct S { int x; int y[2]; };
extern S s[];
extern const int other[];
extern int z;
int z = &arr[1] == &other[1] ? 5 : 6;
const int arr[2] = {4, 5};
const int grid[2][3] = {{1, 2, 3}, {4, 5, 6}};
S s[3];
const int other[2] = {6, 7};
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
