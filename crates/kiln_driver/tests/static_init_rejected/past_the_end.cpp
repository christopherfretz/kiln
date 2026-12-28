// A reference to an element: past the end of an array with a bound is an error, `a[0]` of one without a bound is none.
struct S { const int &m; constexpr S(const int &x) : m(x) {} };
struct A { const int &m; };
extern const int a[];
extern const int never[];
constexpr S first(a[0]), first_never(never[0]);
constexpr A first_aggregate{a[0]};
constexpr S later(a[1]);
constexpr A later_aggregate{a[1]};
constexpr S never_second(never[1]);
extern const int a[] = {3, 4, 5};
constexpr S last(a[2]);
constexpr S end(a[3]);
constexpr A end_aggregate{a[3]};
constexpr const int &end_reference = a[3];
constexpr S far(a[4]);
int z[0];
constexpr S zero(z[0]);
constexpr int heap(int n) {
    int *p = new int[n];
    const int &r = p[n];
    delete[] p;
    return 1;
}
constexpr int empty = heap(0);
struct Z { static int a[]; };
int Z::a[0];
constexpr S completed_zero(Z::a[0]);
extern int b[];
int b[3];
constexpr S completed_end(b[3]);
extern int c[][2];
constexpr S inner_end(c[0][2]);
struct B { int x[2]; int y; };
extern B s[];
constexpr S member_end(s[0].x[2]);
constexpr S scalar_end(*(&s[0].y + 1));
