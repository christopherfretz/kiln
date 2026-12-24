// The object is a member: the bound of `s` does not matter.
extern const int arr[];
extern const int grid[][3];
struct S { int x; int y[2]; };
extern S s[];
extern int z;
int z = (int)__builtin_object_size(&s[1].y[1], 1);
const int arr[2] = {4, 5};
const int grid[2][3] = {{1, 2, 3}, {4, 5, 6}};
S s[3];
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
