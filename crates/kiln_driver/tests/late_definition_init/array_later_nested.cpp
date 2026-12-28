// An array of arrays: only the outer bound is missing.
int peek();
int early = peek();
extern const int m[][2];
int v = m[1][1];
const int *p = m[1];
extern const int m[][2] = {{1, 2}, {3, 4}};
int peek() { return v + *p; }
int main() { return early * 10 + peek(); }
