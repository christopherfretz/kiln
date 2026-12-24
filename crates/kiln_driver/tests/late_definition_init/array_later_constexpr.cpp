// The definition is constexpr: a function reads it after that, before that v starts.
int peek();
int early = peek();
extern const int a[];
int v = a[1];
extern constexpr int a[] = {3, 4};
int w = a[1];
int peek() { return v * 2 + w; }
int main() { return early * 10 + peek(); }
