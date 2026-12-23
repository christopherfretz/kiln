extern const int c;
static int v = c;
const int c = 5;
int main() { return v; }
