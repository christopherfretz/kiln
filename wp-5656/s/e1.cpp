extern "C" int printf(const char *, ...);
struct P { P(int n) : id(n) {} P(const P &) = default; virtual ~P() {} int id; };
template<int I> P vo = P(I);
#if N == 1
int use(); int k = sizeof(vo<4>);
int main() { printf("%d\n", use()); }
#else
int use() { return vo<4>.id; }
#endif
