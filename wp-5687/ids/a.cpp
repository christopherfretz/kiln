// evaluation-time needs
template <class T> struct Late { static inline int count = 7; T v; constexpr Late(T x) : v(x) {} bool operator==(const Late&) const = default; };
template <class T> int Late_oc(T);
template <class T> struct OC { static int m; static const int c; };
template <class T> int OC<T>::m = Late_oc(T());
template <class T> const int OC<T>::c = sizeof(T);
template <class T> constexpr int vt = sizeof(T) + 1;
template <class T> int vd = Late_oc(T());
template <class T> constexpr int viavt() { return vt<T> + OC<T>::c; }
template <class T> int usesvd() { return vd<T> + OC<T>::m; }
int a1 = viavt<long>();
int a2 = true ? viavt<short>() : usesvd<int>();
bool a3 = Late<int>(1) == Late<int>(2);
int a4 = false ? usesvd<char>() : 3;
struct D { virtual ~D(); int x = 1; }; struct E : D { E() = default; };
E a5;
struct Q { int n; ~Q(); }; struct R { Q q; constexpr R(int i) : q{i} {} };
R a6(3); const R& a7 = R(4); const int& a8 = 5;
struct Tup { int i; }; namespace std { using size_t = decltype(sizeof 0); template <class> struct tuple_size; template <size_t, class> struct tuple_element; template <> struct tuple_size<Tup> { static constexpr size_t value = 2; }; template <size_t I> struct tuple_element<I, Tup> { using type = int; }; }
template <std::size_t I> int get(Tup t) { return t.i; }
Tup mk(); auto [b1, b2] = mk(); int arr[2] = {1, 2}; auto [c1, c2] = arr; auto& [e1, e2] = arr;
auto lam = [](int x) { static int in_lambda = Late_oc(x); static int in_lambda_c = 9; return in_lambda + in_lambda_c; };
int l1 = [] { return 4; }(); int l2 = [k = 3] { static const int q = 5; return k + q; }();
constexpr int helper(int n) { struct S { int a[3]; } s{{n, n, n}}; const int& r = s.a[1]; return r; }
int h1 = helper(6);
thread_local int t1 = Late_oc(1); thread_local int t2 = 2;
inline int in1 = Late_oc(2); static int un1 = Late_oc(3); static int un2 = a1;
const char* s1 = __func__ ? "x" : "y";
