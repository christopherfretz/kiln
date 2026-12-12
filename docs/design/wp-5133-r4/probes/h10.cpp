template<const int*> struct XC {};
template<class T> int e1() { int r = 0; template for (static constexpr int e : {1, 2}) { XC<&e> x; r += e; } return r; }
int u1 = e1<int>();
template<class T> int e2() { static constexpr int arr[2] = {1, 2}; int r = 0; template for (constexpr auto& e : arr) { XC<&e> x; r += e; } return r; }
int u2 = e2<int>();
