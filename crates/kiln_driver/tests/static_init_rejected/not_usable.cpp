constexpr int arr[2] = {3, 4};
constexpr const int &pick(double x) { return arr[x / 0.0 > 0]; }
extern const int k;
const int k = 1.0 / 0.0 > 0;
extern const int &r;
const int &r = pick(1);
constexpr int read_k = k;
constexpr int read_r = r;
constexpr const int *address_r = &r;
template <int N> struct X {};
X<k> x;
static_assert(k == 1);
int f(int q) { switch (q) { case k: return 1; } return 0; }
