extern const int c;
[[gnu::used]] static int v = c;
const int c = 5;
int main() { return v; }
