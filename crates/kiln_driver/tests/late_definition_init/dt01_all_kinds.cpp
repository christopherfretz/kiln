extern "C" int puts(const char*);
struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
A arr[2]; static A st; thread_local A tl;
int g(){ static A l; return l.x; }
inline int gi(){ static A l; return l.x; }
template<class T> int gt(){ static A l; return l.x; }
int u=gt<int>();
constexpr A::~A(){}
int main() { return arr[0].x+st.x+tl.x+g()+gi()+gt<long>(); }
