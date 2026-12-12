template<int*> struct X {};
template<const int*> struct XC {};
template<int> struct XI {};
struct P2 { int a; int b; };
template<class T> int s1() { static int arr[2]; static constexpr auto& [a, b] = arr; X<&a> x; return 0; }
int u1 = s1<int>();
template<class T> int s2() { static constexpr P2 p{1, 2}; static constexpr auto& [a, b] = p; XI<a> x; XC<&b> y; return 0; }
int u2 = s2<int>();
template<class T> int s3() { static constexpr int k[2] = {1, 2}; constexpr auto [a, b] = k; int z[a + b]; return sizeof z; }
int u3 = s3<int>();
enum E { e1 = 1 };
template<class T> int s4() { enum L { l1 = 2 }; XI<l1> x; XI<e1> y; int z[l1]; return sizeof z; }
int u4 = s4<int>();
template<class T> int s5(const int p) { static int s; const int n = 2; return [=] { XI<n> x; X<&s> y; int a[n]; return (int)sizeof a + p; }(); }
int u5 = s5<int>(1);
