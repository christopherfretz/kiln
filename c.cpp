// No template function: the first use of D<int> is the member access itself.
struct E { int m; };
template <class T> struct D : E { using eh = E; };
extern D<int> &r;
int g() { return r.eh::m; }
int main() { return 0; }
