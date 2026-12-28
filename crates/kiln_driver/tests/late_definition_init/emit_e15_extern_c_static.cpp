extern const int c;
namespace { const long v = c + 1; const int &r = c; }
const int c = 5;
int main() { return (int)v + (&r == &c); }
