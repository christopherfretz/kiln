// A list of one element holds the whole value of a `_Complex` object, also at
// namespace scope.
_Complex double a = {3};
_Complex int b = {3};
const _Complex double c[] = {{3}, {4.0}};
int main() { return (int)__real__ a + 4 * __real__ b + (int)__real__ c[1] + (int)__imag__ a + __imag__ b; }
