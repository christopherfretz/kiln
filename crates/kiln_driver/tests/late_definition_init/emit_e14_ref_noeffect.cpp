extern const int c;
struct S { static const int &r; };
static const int &v = c;
const int c = 5;
int main() { return v; }
