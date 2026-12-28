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
